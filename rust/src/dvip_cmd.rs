use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize)]
pub struct NetAdapter {
    pub name: String,
    pub ip: String,
    pub netmask: String,
    pub prefix_len: u8,
    pub broadcast: String,
    pub is_link_local: bool,
}

pub fn list_ipv4_adapters() -> Vec<NetAdapter> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for iface in ifaces {
        if let if_addrs::IfAddr::V4(v4) = iface.addr {
            if v4.ip.is_loopback() {
                continue;
            }
            let ip_u = u32::from(v4.ip);
            let mask_u = u32::from(v4.netmask);
            let prefix_len = mask_u.count_ones() as u8;
            let broadcast = Ipv4Addr::from(ip_u | !mask_u);
            out.push(NetAdapter {
                name: iface.name,
                ip: v4.ip.to_string(),
                netmask: v4.netmask.to_string(),
                prefix_len,
                broadcast: broadcast.to_string(),
                is_link_local: v4.ip.is_link_local(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.is_link_local
            .cmp(&b.is_link_local)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.ip.cmp(&b.ip))
    });
    out
}

pub fn parse_user_mem(raw: &[u8]) -> Result<Value, String> {
    if raw.len() < 20 || (raw.len() - 20) % 8 != 0 {
        return Err(format!(
            "Invalid .mem size {} (expected 20 + N*8 bytes)",
            raw.len()
        ));
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
    };
    let fmt_ver = read_u32(0);
    let h1 = read_u32(4);
    let h2 = read_u32(8);
    let h3 = read_u32(12);
    let fw_ver = read_u32(16);
    let fw_str = format!(
        "{}.{}.{}.{}",
        (fw_ver >> 24) & 0xFF,
        (fw_ver >> 16) & 0xFF,
        (fw_ver >> 8) & 0xFF,
        fw_ver & 0xFF
    );
    let pair_count = (raw.len() - 20) / 8;
    let mut sections: BTreeMap<String, usize> = BTreeMap::new();
    let mut reg: BTreeMap<u32, u32> = BTreeMap::new();
    for i in 0..pair_count {
        let off = 20 + i * 8;
        let cid = read_u32(off);
        let val = read_u32(off + 4);
        let skey = format!("S{:02}", cid >> 16);
        *sections.entry(skey).or_insert(0) += 1;
        reg.insert(cid, val);
    }

    Ok(json!({
        "bytes": raw.len(),
        "format_ver": fmt_ver,
        "header_hex": [
            format!("0x{h1:08x}"),
            format!("0x{h2:08x}"),
            format!("0x{h3:08x}"),
        ],
        "fw_version": fw_str,
        "fw_hex": format!("0x{fw_ver:08x}"),
        "pair_count": pair_count,
        "sections": sections,
        "summary": {
            "standard": reg.get(&0x00010000),
            "pgm": reg.get(&0x00020056),
            "pvw": reg.get(&0x00020057),
            "trans_type": reg.get(&0x00020058),
            "wipe_pattern": reg.get(&0x00020000),
            "me_rate": reg.get(&0x00070003),
            "hdmi1": reg.get(&0x0005000F),
            "sdi1": reg.get(&0x00050010),
            "audio_mode": reg.get(&0x00060002),
            "audio_src": reg.get(&0x00060000),
        }
    }))
}

fn scan_single_bind(
    bind_ip: Ipv4Addr,
    netmask: Ipv4Addr,
    broadcast: Ipv4Addr,
    adapter_name: &str,
    timeout_ms: u64,
    fallback_target_ip: Option<Ipv4Addr>,
) -> Vec<Value> {
    let pkt = b"\x00\x0b\x80\x00ETH_REQ";
    let mut found: BTreeMap<String, Value> = BTreeMap::new();
    let Ok(sock) = UdpSocket::bind((bind_ip, 0)) else {
        return Vec::new();
    };
    let _ = sock.set_broadcast(true);
    let _ = sock.send_to(pkt, (broadcast, 5002));
    if broadcast != Ipv4Addr::BROADCAST {
        let _ = sock.send_to(pkt, (Ipv4Addr::BROADCAST, 5002));
    }
    if let Some(tip) = fallback_target_ip {
        let bind_u = u32::from(bind_ip);
        let mask_u = u32::from(netmask);
        let tip_u = u32::from(tip);
        if (bind_u == 0) || ((tip_u & mask_u) == (bind_u & mask_u)) {
            let _ = sock.send_to(pkt, (tip, 5002));
        }
    }

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut buf = [0u8; 1024];
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem = deadline.duration_since(now);
        let _ = sock.set_read_timeout(Some(rem));
        let Ok((n, addr)) = sock.recv_from(&mut buf) else {
            break;
        };
        if n != 47 {
            continue;
        }
        let data = &buf[..47];
        let pkt_len = i16::from_be_bytes([data[0], data[1]]);
        let typecode = data[2];
        let cmd = data[3];
        if pkt_len != 47 || typecode != 128 || cmd != 0 {
            continue;
        }
        let dhcp = data[4] != 0;
        let host_raw = &data[5..20];
        let end = host_raw.iter().position(|&b| b == 0).unwrap_or(host_raw.len());
        let hostname = String::from_utf8_lossy(&host_raw[..end]).into_owned();
        let mac = format!(
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            data[21], data[22], data[23], data[24], data[25], data[26]
        );
        let ip_s = format!("{}.{}.{}.{}", data[27], data[28], data[29], data[30]);
        let mask_s = format!("{}.{}.{}.{}", data[31], data[32], data[33], data[34]);
        let gw_s = format!("{}.{}.{}.{}", data[35], data[36], data[37], data[38]);
        let dns1 = format!("{}.{}.{}.{}", data[39], data[40], data[41], data[42]);
        let dns2 = format!("{}.{}.{}.{}", data[43], data[44], data[45], data[46]);

        found.insert(
            ip_s.clone(),
            json!({
                "hostname": hostname,
                "dhcp": dhcp,
                "mac": mac,
                "ip": ip_s,
                "netmask": mask_s,
                "gateway": gw_s,
                "dns1": dns1,
                "dns2": dns2,
                "from": addr.ip().to_string(),
                "adapter": if bind_ip.is_unspecified() {
                    "OS Default (0.0.0.0)".to_string()
                } else {
                    format!("{adapter_name} ({bind_ip})")
                },
            }),
        );
    }
    found.into_values().collect()
}

pub fn discover_switchers_on_adapter(
    timeout_ms: u64,
    adapter_ip: Option<&str>,
    fallback_target_ip: Option<&str>,
) -> Vec<Value> {
    let tip = fallback_target_ip
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
        .and_then(|s| s.parse::<Ipv4Addr>().ok());

    let adapters = list_ipv4_adapters();

    if let Some(sel) = adapter_ip.map(str::trim).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all")) {
        if let Some(a) = adapters.iter().find(|a| a.ip == sel) {
            if let (Ok(ip), Ok(mask), Ok(bcast)) = (
                a.ip.parse::<Ipv4Addr>(),
                a.netmask.parse::<Ipv4Addr>(),
                a.broadcast.parse::<Ipv4Addr>(),
            ) {
                return scan_single_bind(ip, mask, bcast, &a.name, timeout_ms, tip);
            }
        }
        if let Ok(ip) = sel.parse::<Ipv4Addr>() {
            let mask = Ipv4Addr::new(255, 255, 255, 0);
            let bcast = Ipv4Addr::from(u32::from(ip) | !u32::from(mask));
            return scan_single_bind(ip, mask, bcast, sel, timeout_ms, tip);
        }
        return Vec::new();
    }

    let targets: Vec<NetAdapter> = {
        let non_ll: Vec<NetAdapter> = adapters.iter().filter(|a| !a.is_link_local).cloned().collect();
        if non_ll.is_empty() { adapters } else { non_ll }
    };

    if targets.is_empty() {
        return scan_single_bind(
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::BROADCAST,
            "Default",
            timeout_ms,
            tip,
        );
    }

    let mut merged: BTreeMap<String, Value> = BTreeMap::new();
    std::thread::scope(|scope| {
        let handles: Vec<_> = targets
            .iter()
            .filter_map(|a| {
                let ip = a.ip.parse::<Ipv4Addr>().ok()?;
                let mask = a.netmask.parse::<Ipv4Addr>().ok()?;
                let bcast = a.broadcast.parse::<Ipv4Addr>().ok()?;
                let name = a.name.clone();
                Some(scope.spawn(move || {
                    scan_single_bind(ip, mask, bcast, &name, timeout_ms, tip)
                }))
            })
            .collect();
        for h in handles {
            if let Ok(items) = h.join() {
                for item in items {
                    if let Some(ip_s) = item.get("ip").and_then(|v| v.as_str()) {
                        merged.entry(ip_s.to_string()).or_insert(item);
                    }
                }
            }
        }
    });
    merged.into_values().collect()
}

pub fn discover_switchers(timeout_ms: u64, target_ip: Option<&str>) -> Vec<Value> {
    discover_switchers_on_adapter(timeout_ms, None, target_ip)
}

fn recv_exact(stream: &mut TcpStream, n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    stream
        .read_exact(&mut buf)
        .map_err(|e| format!("Command connection read error: {e}"))?;
    Ok(buf)
}

fn decode_utf16le_slice(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

fn encode_utf16le_fixed(s: &str, max_chars: usize, fixed_bytes: usize) -> (usize, Vec<u8>) {
    let clipped: String = s.chars().take(max_chars).collect();
    let units: Vec<u16> = clipped.encode_utf16().collect();
    let count = units.len();
    let mut out = vec![0u8; fixed_bytes];
    for (i, u) in units.iter().enumerate() {
        let off = i * 2;
        if off + 2 > fixed_bytes {
            break;
        }
        out[off..off + 2].copy_from_slice(&u.to_le_bytes());
    }
    (count, out)
}

fn encode_utf16le_aligned(s: &str, max_chars: usize, min_bytes: usize) -> (usize, Vec<u8>) {
    let clipped: String = s.chars().take(max_chars).collect();
    let units: Vec<u16> = clipped.encode_utf16().collect();
    let count = units.len();
    let raw_len = count * 2;
    let padded_len = min_bytes.max(((raw_len + 3) / 4) * 4);
    let mut out = vec![0u8; padded_len];
    for (i, u) in units.iter().enumerate() {
        out[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
    }
    (count, out)
}

pub fn encode_input_names_payload(names: &[String]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(576);
    for i in 0..16 {
        let raw_str = names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Input {}", i + 1));
        let (char_units, utf16) = encode_utf16le_fixed(&raw_str, 16, 32);
        payload.extend_from_slice(&(char_units as u32).to_le_bytes());
        payload.extend_from_slice(&utf16);
    }
    payload
}

pub fn decode_input_names_payload(buf: &[u8]) -> Vec<String> {
    let records = (buf.len() / 36).min(16);
    let mut names = Vec::with_capacity(records);
    for i in 0..records {
        let rec = &buf[i * 36..(i + 1) * 36];
        let cnt = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]) as usize;
        if cnt == 0 {
            names.push(String::new());
            continue;
        }
        let n = cnt.min(16);
        let text = decode_utf16le_slice(&rec[4..4 + n * 2])
            .trim_end()
            .to_string();
        names.push(text);
    }
    names
}

struct CmdConn {
    sock: Option<TcpStream>,
}

pub struct SE650CommandClient {
    ip: RwLock<String>,
    alloc_port: u16,
    timeout: Duration,
    cmd_port_getter: Arc<dyn Fn() -> Option<u16> + Send + Sync>,
    conn: Mutex<CmdConn>,
}

impl SE650CommandClient {
    pub fn new(
        ip: String,
        alloc_port: u16,
        cmd_port_getter: Arc<dyn Fn() -> Option<u16> + Send + Sync>,
    ) -> Self {
        Self {
            ip: RwLock::new(ip),
            alloc_port,
            timeout: Duration::from_secs(8),
            cmd_port_getter,
            conn: Mutex::new(CmdConn { sock: None }),
        }
    }

    pub fn set_ip(&self, new_ip: String) {
        {
            let mut w = self.ip.write().unwrap();
            *w = new_ip;
        }
        self.conn.lock().unwrap().sock = None;
    }

    fn get_ip(&self) -> String {
        self.ip.read().unwrap().clone()
    }

    fn ensure_connected_locked<'a>(&self, guard: &'a mut CmdConn) -> Result<&'a mut TcpStream, String> {
        if guard.sock.is_some() {
            return Ok(guard.sock.as_mut().unwrap());
        }
        let ip = self.get_ip();
        let cmd_port = match (self.cmd_port_getter)() {
            Some(p) if p >= 5000 => p,
            _ => {
                let addr: SocketAddr = format!("{ip}:{}", self.alloc_port)
                    .parse()
                    .map_err(|e| format!("Invalid allocator address: {e}"))?;
                let mut alloc = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
                    .map_err(|e| format!("Allocator connect failed: {e}"))?;
                let _ = alloc.set_read_timeout(Some(Duration::from_secs(4)));
                let _ = alloc.set_write_timeout(Some(Duration::from_secs(4)));
                let mut req = [0u8; 8];
                req[0..4].copy_from_slice(&8u32.to_le_bytes());
                req[4..8].copy_from_slice(&0x55AA0001u32.to_le_bytes());
                alloc
                    .write_all(&req)
                    .map_err(|e| format!("Allocator write failed: {e}"))?;
                let resp = recv_exact(&mut alloc, 8)?;
                let rlen = u32::from_le_bytes([resp[0], resp[1], resp[2], resp[3]]);
                let rval = u32::from_le_bytes([resp[4], resp[5], resp[6], resp[7]]);
                if rlen != 8 || (rval >> 16) != 0xAA55 {
                    return Err(format!(
                        "Unexpected DVIP allocator reply: len={rlen}, val=0x{rval:08x}"
                    ));
                }
                ((rval & 0xFFFF) as u16) + 1
            }
        };

        let addr: SocketAddr = format!("{ip}:{cmd_port}")
            .parse()
            .map_err(|e| format!("Invalid command port address: {e}"))?;
        let sock = TcpStream::connect_timeout(&addr, self.timeout)
            .map_err(|e| format!("Connect command port {cmd_port} failed: {e}"))?;
        let _ = sock.set_read_timeout(Some(self.timeout));
        let _ = sock.set_write_timeout(Some(self.timeout));
        let _ = sock.set_nodelay(true);
        guard.sock = Some(sock);
        Ok(guard.sock.as_mut().unwrap())
    }

    fn build_packet(cmd_id: u32, words: &[u32], raw: &[u8]) -> Vec<u8> {
        let total = 4 + 4 + words.len() * 4 + raw.len();
        let mut pkt = Vec::with_capacity(total);
        pkt.extend_from_slice(&(total as u32).to_le_bytes());
        pkt.extend_from_slice(&cmd_id.to_le_bytes());
        for &w in words {
            pkt.extend_from_slice(&w.to_le_bytes());
        }
        pkt.extend_from_slice(raw);
        pkt
    }

    fn txn_step_sock(
        sock: &mut TcpStream,
        cmd_id: u32,
        words: &[u32],
        raw: &[u8],
    ) -> Result<(usize, Vec<u8>), String> {
        let pkt = Self::build_packet(cmd_id, words, raw);
        sock.write_all(&pkt)
            .map_err(|e| format!("Command {cmd_id} write error: {e}"))?;
        let hdr = recv_exact(sock, 4)?;
        let rlen = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        if !(4..=8_388_608).contains(&rlen) {
            return Err(format!("Invalid command reply length: {rlen}"));
        }
        let rest = recv_exact(sock, rlen - 4)?;
        Ok((rlen, rest))
    }

    fn exchange_locked(
        &self,
        guard: &mut CmdConn,
        cmd_id: u32,
        words: &[u32],
        raw: &[u8],
    ) -> Result<(usize, Vec<u8>), String> {
        let mut last_err = String::new();
        for attempt in 0..2 {
            let res = (|| -> Result<(usize, Vec<u8>), String> {
                let sock = self.ensure_connected_locked(guard)?;
                Self::txn_step_sock(sock, cmd_id, words, raw)
            })();
            match res {
                Ok(ok) => return Ok(ok),
                Err(err) => {
                    last_err = err;
                    guard.sock = None;
                    if attempt == 0 {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
        Err(format!(
            "Command {cmd_id} failed on {}: {last_err}",
            self.get_ip()
        ))
    }

    pub fn get_name(&self, file_type: u32, slot: u32) -> Result<String, String> {
        let mut guard = self.conn.lock().unwrap();
        let (_, rest) = self.exchange_locked(&mut guard, 0x0B, &[file_type, slot], &[])?;
        if rest.len() < 8 {
            return Ok(String::new());
        }
        let ok = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let cnt = rest[4] as usize;
        if ok == 0 || cnt == 0 {
            return Ok(String::new());
        }
        let end = rest.len().min(8 + cnt * 2);
        Ok(decode_utf16le_slice(&rest[8..end]))
    }

    pub fn set_name(&self, file_type: u32, slot: u32, name: &str) -> Result<(), String> {
        let (cnt, payload) = encode_utf16le_aligned(name, 12, 24);
        let mut guard = self.conn.lock().unwrap();
        self.exchange_locked(&mut guard, 0x0C, &[file_type, slot, cnt as u32], &payload)?;
        Ok(())
    }

    pub fn get_mini_pic(&self, file_type: u32, slot: u32) -> Result<Vec<u8>, String> {
        let mut guard = self.conn.lock().unwrap();
        let (rlen, rest) = self.exchange_locked(&mut guard, 8, &[file_type, slot], &[])?;
        if rest.len() < 8 + 0x5100 {
            return Err(format!(
                "Mini-pic missing/empty for type={file_type} slot={slot} (rlen={rlen})"
            ));
        }
        let ok = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        if ok == 0 {
            return Err(format!(
                "Mini-pic read rejected for type={file_type} slot={slot}"
            ));
        }
        Ok(rest[8..8 + 0x5100].to_vec())
    }

    pub fn store_mini_pic(&self, file_type: u32, slot: u32, data: &[u8]) -> Result<(), String> {
        if data.len() != 0x5100 {
            return Err(format!(
                "Mini-pic must be exactly {} bytes, got {}",
                0x5100,
                data.len()
            ));
        }
        let mut guard = self.conn.lock().unwrap();
        let res = (|| -> Result<(), String> {
            let sock = self.ensure_connected_locked(&mut guard)?;
            let (_, rest) = Self::txn_step_sock(sock, 3, &[file_type, slot, 1], &[])?;
            if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
                return Err(format!(
                    "Mini-pic open write rejected for type={file_type} slot={slot}"
                ));
            }
            for (chunk_idx, chunk) in data.chunks(4000).enumerate() {
                let (_, ack) =
                    Self::txn_step_sock(sock, 6, &[chunk.len() as u32, chunk_idx as u32], chunk)?;
                if ack.len() < 8
                    || u32::from_le_bytes([ack[4], ack[5], ack[6], ack[7]]) != chunk_idx as u32
                {
                    return Err(format!("Mini-pic chunk {chunk_idx} ACK mismatch"));
                }
            }
            Self::txn_step_sock(sock, 4, &[], &[])?;
            Ok(())
        })();
        if res.is_err() {
            guard.sock = None;
        }
        res
    }

    pub fn get_still_pic(&self, slot: u32) -> Result<Vec<u8>, String> {
        let mut guard = self.conn.lock().unwrap();
        let res = (|| -> Result<Vec<u8>, String> {
            let sock = self.ensure_connected_locked(&mut guard)?;
            let (_, rest) = Self::txn_step_sock(sock, 2, &[slot, 0], &[])?;
            if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
                return Err(format!("Still #{slot} tidak tersedia atau ditolak SE-650"));
            }
            let mut buf = Vec::new();
            loop {
                let (_, c_rest) = Self::txn_step_sock(sock, 5, &[4000], &[])?;
                if c_rest.len() < 8 {
                    break;
                }
                let csz = u32::from_le_bytes([c_rest[4], c_rest[5], c_rest[6], c_rest[7]]) as usize;
                if csz == 0 {
                    break;
                }
                let end = c_rest.len().min(8 + csz);
                buf.extend_from_slice(&c_rest[8..end]);
            }
            Self::txn_step_sock(sock, 4, &[], &[])?;
            Ok(buf)
        })();
        if res.is_err() {
            guard.sock = None;
        }
        res
    }

    pub fn store_still_pic(&self, slot: u32, data: &[u8]) -> Result<(), String> {
        if data.len() < 20 {
            return Err("Still .pic data too short".to_string());
        }
        let mut guard = self.conn.lock().unwrap();
        let res = (|| -> Result<(), String> {
            let sock = self.ensure_connected_locked(&mut guard)?;
            let (_, rest) = Self::txn_step_sock(sock, 2, &[slot, 1], &[])?;
            if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
                return Err(format!("Still #{slot} open write ditolak SE-650"));
            }
            for (chunk_idx, chunk) in data.chunks(0x4000).enumerate() {
                let (_, ack) =
                    Self::txn_step_sock(sock, 6, &[chunk.len() as u32, chunk_idx as u32], chunk)?;
                if ack.len() < 8
                    || u32::from_le_bytes([ack[4], ack[5], ack[6], ack[7]]) != chunk_idx as u32
                {
                    return Err(format!("Still #{slot} chunk {chunk_idx} ACK mismatch"));
                }
            }
            std::thread::sleep(Duration::from_millis(50));
            Self::txn_step_sock(sock, 4, &[], &[])?;
            Ok(())
        })();
        if res.is_err() {
            guard.sock = None;
        }
        res
    }

    pub fn get_user_mem(&self, slot: u32) -> Result<Vec<u8>, String> {
        let mut guard = self.conn.lock().unwrap();
        let (rlen, rest) = self.exchange_locked(&mut guard, 0x0D, &[slot], &[])?;
        if rest.len() < 4 {
            return Err(format!("Empty response for User Memory #{slot}"));
        }
        let ok = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        if ok == 0 || rlen <= 8 {
            return Err(format!("User Memory #{slot} kosong atau tidak tersedia"));
        }
        Ok(rest[4..].to_vec())
    }

    pub fn store_user_mem(&self, slot: u32, data: &[u8]) -> Result<(), String> {
        if data.is_empty() {
            return Err("Empty .mem data".to_string());
        }
        let mut guard = self.conn.lock().unwrap();
        let (_, rest) = self.exchange_locked(&mut guard, 0x0E, &[slot], data)?;
        if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
            return Err(format!("Store User Memory #{slot} ditolak SE-650"));
        }
        Ok(())
    }

    pub fn get_input_names(&self, idx: u32) -> Result<Vec<String>, String> {
        let mut guard = self.conn.lock().unwrap();
        let res = (|| -> Result<Vec<String>, String> {
            let sock = self.ensure_connected_locked(&mut guard)?;
            let (_, rest) = Self::txn_step_sock(sock, 18, &[idx, 0], &[])?;
            if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
                return Err(format!("get_input_names(idx={idx}) ditolak SE-650"));
            }
            let mut buf = Vec::with_capacity(576);
            loop {
                let (_, c_rest) = Self::txn_step_sock(sock, 5, &[4000], &[])?;
                if c_rest.len() < 8 {
                    break;
                }
                let ok = u32::from_le_bytes([c_rest[0], c_rest[1], c_rest[2], c_rest[3]]);
                let csz = u32::from_le_bytes([c_rest[4], c_rest[5], c_rest[6], c_rest[7]]) as usize;
                if ok == 0 || csz == 0 {
                    break;
                }
                let end = c_rest.len().min(8 + csz);
                buf.extend_from_slice(&c_rest[8..end]);
            }
            Self::txn_step_sock(sock, 4, &[], &[])?;
            Ok(decode_input_names_payload(&buf))
        })();
        if res.is_err() {
            guard.sock = None;
        }
        res
    }

    pub fn store_input_names(&self, names: &[String], idx: u32) -> Result<(), String> {
        let payload = encode_input_names_payload(names);
        let mut guard = self.conn.lock().unwrap();
        let res = (|| -> Result<(), String> {
            let sock = self.ensure_connected_locked(&mut guard)?;
            let (_, rest) = Self::txn_step_sock(sock, 18, &[idx, 1], &[])?;
            if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
                return Err(format!("store_input_names(idx={idx}) open write ditolak"));
            }
            let (_, ack) = Self::txn_step_sock(sock, 6, &[payload.len() as u32, 0], &payload)?;
            if ack.len() < 8 || u32::from_le_bytes([ack[4], ack[5], ack[6], ack[7]]) != 0 {
                return Err("store_input_names chunk 0 ACK mismatch".to_string());
            }
            Self::txn_step_sock(sock, 4, &[], &[])?;
            Ok(())
        })();
        if res.is_err() {
            guard.sock = None;
        }
        res
    }

    pub fn chroma_keyer_auto(&self, keyer_idx: u32) -> Result<(), String> {
        let idx = if keyer_idx == 1 { 1 } else { 0 };
        let mut guard = self.conn.lock().unwrap();
        self.exchange_locked(&mut guard, 20, &[idx], &[])?;
        Ok(())
    }

    pub fn send_menu_command(&self, menu_cmd: u32) -> Result<(), String> {
        let mut guard = self.conn.lock().unwrap();
        self.exchange_locked(&mut guard, 21, &[menu_cmd], &[])?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn stream_control(&self, start: bool) -> Result<(), String> {
        let mut guard = self.conn.lock().unwrap();
        self.exchange_locked(&mut guard, 15, &[if start { 1 } else { 2 }, 0], &[])?;
        Ok(())
    }

    pub fn get_live_input_name(&self, inp: u32) -> Result<String, String> {
        if !(1..=4).contains(&inp) {
            return Err(format!("SE-650 live input index must be 1..4, got {inp}"));
        }
        let mut guard = self.conn.lock().unwrap();
        let (_, rest) = self.exchange_locked(&mut guard, 9, &[inp], &[])?;
        if rest.len() < 8 {
            return Ok(String::new());
        }
        let ok = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let cnt = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        if ok == 0 || cnt == 0 {
            return Ok(String::new());
        }
        let end = rest.len().min(8 + cnt * 2);
        Ok(decode_utf16le_slice(&rest[8..end])
            .trim_end_matches(|c| c == '\0' || c == ' ')
            .to_string())
    }

    pub fn get_all_live_input_names(&self, count: u32) -> Result<Vec<String>, String> {
        let limit = count.clamp(1, 4);
        let mut out = Vec::with_capacity(limit as usize);
        for i in 1..=limit {
            out.push(self.get_live_input_name(i)?);
        }
        Ok(out)
    }

    pub fn set_live_input_name(&self, inp: u32, name: &str) -> Result<(), String> {
        if !(1..=4).contains(&inp) {
            return Err(format!("SE-650 live input index must be 1..4, got {inp}"));
        }
        let (cnt, payload) = encode_utf16le_aligned(name.trim(), 15, 4);
        let mut guard = self.conn.lock().unwrap();
        let (_, rest) = self.exchange_locked(&mut guard, 10, &[inp, cnt as u32], &payload)?;
        if rest.len() < 4 || u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) == 0 {
            return Err(format!("set_live_input_name(inp={inp}) ditolak SE-650"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_input_names_roundtrip_576b() {
        let raw = encode_input_names_payload(&["Cam1".to_string(), "".to_string()]);
        assert_eq!(raw.len(), 576);
        let cnt0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        assert_eq!(cnt0, 4);
        assert_eq!(&raw[4..12], b"C\x00a\x00m\x001\x00");
        assert!(raw[12..36].iter().all(|&b| b == 0));
        let cnt1 = u32::from_le_bytes([raw[36], raw[37], raw[38], raw[39]]);
        assert_eq!(cnt1, 0);
        let parsed = decode_input_names_payload(&raw);
        assert_eq!(parsed[0], "Cam1");
        assert_eq!(parsed[1], "");
        assert_eq!(parsed[2], "Input 3");
    }

    #[test]
    fn test_live_input_bounds_check() {
        let client = SE650CommandClient::new(
            "127.0.0.1".to_string(),
            5009,
            Arc::new(|| None),
        );
        assert!(client.get_live_input_name(0).is_err());
        assert!(client.get_live_input_name(5).is_err());
        assert!(client.set_live_input_name(0, "x").is_err());
        assert!(client.set_live_input_name(5, "x").is_err());
    }
}
