use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;

const IGNORED_JITTER_CIDS: &[u32] = &[0x00020087];

pub fn float_to_u32(val: f32) -> u32 {
    val.to_bits()
}

pub fn u32_to_float(val: u32) -> f32 {
    f32::from_bits(val)
}

fn round2(val: f64) -> f64 {
    let r = (val * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

fn get_f(s: &BTreeMap<u32, u32>, cid: u32, default: f64) -> f64 {
    match s.get(&cid) {
        Some(&bits) => {
            let v = u32_to_float(bits) as f64;
            if v.is_finite() { round2(v) } else { default }
        }
        None => default,
    }
}

fn u32_to_ip(val: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (val >> 24) & 0xFF,
        (val >> 16) & 0xFF,
        (val >> 8) & 0xFF,
        val & 0xFF
    )
}

fn decode_bitmask(s: &BTreeMap<u32, u32>, section: u32) -> Vec<u32> {
    let mut slots = Vec::new();
    let base = section << 16;
    for w in 0..32u32 {
        let mask = *s.get(&(base | w)).unwrap_or(&0);
        if mask == 0 {
            continue;
        }
        for b in 0..32u32 {
            if ((mask >> b) & 1) != 0 {
                slots.push(w * 32 + b);
            }
        }
    }
    slots
}

fn recv_exact(stream: &mut TcpStream, n: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf)?;
    Ok(buf)
}

fn recv_packet(stream: &mut TcpStream) -> Result<(u32, Vec<(u32, u32)>), String> {
    let hdr = recv_exact(stream, 4).map_err(|e| format!("DVIP header read error: {e}"))?;
    let total_len = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
    if !(8..=1_048_576).contains(&total_len) {
        return Err(format!("Invalid DVIP packet length: {total_len}"));
    }
    let rest = recv_exact(stream, total_len - 4).map_err(|e| format!("DVIP payload read error: {e}"))?;
    let flags = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
    let mut pairs = Vec::new();
    let mut off = 4usize;
    while off + 8 <= rest.len() {
        let cid = u32::from_le_bytes([rest[off], rest[off + 1], rest[off + 2], rest[off + 3]]);
        let val = u32::from_le_bytes([rest[off + 4], rest[off + 5], rest[off + 6], rest[off + 7]]);
        pairs.push((cid, val));
        off += 8;
    }
    Ok((flags, pairs))
}

fn connect_with_timeout(ip: &str, port: u16, timeout: Duration) -> Result<TcpStream, String> {
    let addr: SocketAddr = format!("{ip}:{port}")
        .parse()
        .map_err(|e| format!("Invalid address {ip}:{port}: {e}"))?;
    let stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("Connect to {ip}:{port} failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

struct SharedState {
    state: BTreeMap<u32, u32>,
    outbox: Vec<(u32, u32)>,
    connected: bool,
    rt_port: Option<u16>,
    error: Option<String>,
    version: u64,
}

#[derive(Clone, serde::Deserialize)]
pub struct BatchItem {
    pub cid: Value,
    pub value: Value,
    #[serde(default)]
    pub is_float: bool,
}

pub fn parse_json_u32(v: &Value) -> Result<u32, String> {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(u as u32)
            } else if let Some(i) = n.as_i64() {
                Ok(i as u32)
            } else {
                Err(format!("Invalid integer number: {n}"))
            }
        }
        Value::String(s) => {
            let t = s.trim();
            if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                u32::from_str_radix(hex, 16).map_err(|e| format!("Invalid hex '{t}': {e}"))
            } else if t.starts_with('-') {
                t.parse::<i64>()
                    .map(|i| i as u32)
                    .map_err(|e| format!("Invalid signed int '{t}': {e}"))
            } else {
                t.parse::<u32>()
                    .map_err(|e| format!("Invalid uint '{t}': {e}"))
            }
        }
        _ => Err(format!("Expected integer or hex string, got {v}")),
    }
}

pub fn parse_json_f64(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| format!("Invalid float: {n}")),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|e| format!("Invalid float '{s}': {e}")),
        _ => Err(format!("Expected float, got {v}")),
    }
}

pub struct SE650Client {
    ip: RwLock<String>,
    pub alloc_port: u16,
    shared: Arc<Mutex<SharedState>>,
    tx_ver: watch::Sender<u64>,
    stop: Arc<AtomicBool>,
    reconnect_gen: AtomicU64,
}

impl SE650Client {
    pub fn new(ip: String, alloc_port: u16) -> Arc<Self> {
        let (tx_ver, _) = watch::channel(0u64);
        Arc::new(Self {
            ip: RwLock::new(ip),
            alloc_port,
            shared: Arc::new(Mutex::new(SharedState {
                state: BTreeMap::new(),
                outbox: Vec::new(),
                connected: false,
                rt_port: None,
                error: None,
                version: 0,
            })),
            tx_ver,
            stop: Arc::new(AtomicBool::new(false)),
            reconnect_gen: AtomicU64::new(0),
        })
    }

    pub fn get_ip(&self) -> String {
        self.ip.read().unwrap().clone()
    }

    pub fn set_ip(&self, new_ip: String) {
        {
            let mut w = self.ip.write().unwrap();
            *w = new_ip;
        }
        self.reconnect_gen.fetch_add(1, Ordering::SeqCst);
        let new_ver = {
            let mut guard = self.shared.lock().unwrap();
            guard.state.clear();
            guard.outbox.clear();
            guard.connected = false;
            guard.rt_port = None;
            guard.error = None;
            guard.version += 1;
            guard.version
        };
        let _ = self.tx_ver.send(new_ver);
    }

    pub fn start(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("se650-dvip".to_string())
            .spawn(move || me.run_loop())
            .expect("failed to spawn se650-dvip thread");
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.reconnect_gen.fetch_add(1, Ordering::SeqCst);
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.tx_ver.subscribe()
    }

    fn allocate_rt_port(&self, ip: &str) -> Result<u16, String> {
        let mut sock = connect_with_timeout(ip, self.alloc_port, Duration::from_secs(3))?;
        let mut req = [0u8; 8];
        req[0..4].copy_from_slice(&8u32.to_le_bytes());
        req[4..8].copy_from_slice(&0x55AA0001u32.to_le_bytes());
        sock.write_all(&req)
            .map_err(|e| format!("Allocator write failed: {e}"))?;
        let resp = recv_exact(&mut sock, 8).map_err(|e| format!("Allocator read failed: {e}"))?;
        let rlen = u32::from_le_bytes([resp[0], resp[1], resp[2], resp[3]]);
        let rval = u32::from_le_bytes([resp[4], resp[5], resp[6], resp[7]]);
        if rlen != 8 || (rval >> 16) != 0xAA55 {
            return Err(format!(
                "Unexpected allocator response: len={rlen}, val=0x{rval:08x}"
            ));
        }
        Ok((rval & 0xFFFF) as u16)
    }

    fn run_loop(&self) {
        while !self.stop.load(Ordering::SeqCst) {
            let gen = self.reconnect_gen.load(Ordering::SeqCst);
            let ip = self.get_ip();
            let res: Result<(), String> = (|| {
                let rt_port = self.allocate_rt_port(&ip)?;
                let mut sock = connect_with_timeout(&ip, rt_port, Duration::from_secs(5))?;
                let mut synced = false;
                let mut local_state: BTreeMap<u32, u32> = BTreeMap::new();

                while !self.stop.load(Ordering::SeqCst)
                    && self.reconnect_gen.load(Ordering::SeqCst) == gen
                {
                    let (_, pairs) = recv_packet(&mut sock)?;

                    let mut tx_pairs = Vec::new();
                    if synced {
                        let mut guard = self.shared.lock().unwrap();
                        if !guard.outbox.is_empty() {
                            std::mem::swap(&mut tx_pairs, &mut guard.outbox);
                        }
                    }

                    if !tx_pairs.is_empty() {
                        let pkt_len = (8 + 8 * tx_pairs.len()) as u32;
                        let mut pkt = Vec::with_capacity(pkt_len as usize);
                        pkt.extend_from_slice(&pkt_len.to_le_bytes());
                        pkt.extend_from_slice(&0u32.to_le_bytes());
                        for (cid, val) in tx_pairs {
                            pkt.extend_from_slice(&cid.to_le_bytes());
                            pkt.extend_from_slice(&val.to_le_bytes());
                        }
                        sock.write_all(&pkt)
                            .map_err(|e| format!("DVIP write failed: {e}"))?;
                    } else {
                        let mut hb = [0u8; 8];
                        hb[0..4].copy_from_slice(&8u32.to_le_bytes());
                        sock.write_all(&hb)
                            .map_err(|e| format!("DVIP heartbeat write failed: {e}"))?;
                    }

                    if pairs.is_empty() {
                        if !synced && !local_state.is_empty() {
                            synced = true;
                            let new_ver = {
                                let mut guard = self.shared.lock().unwrap();
                                guard.state = local_state.clone();
                                guard.connected = true;
                                guard.rt_port = Some(rt_port);
                                guard.error = None;
                                guard.version += 1;
                                guard.version
                            };
                            let _ = self.tx_ver.send(new_ver);
                        }
                        continue;
                    }

                    if !synced {
                        for (cid, val) in pairs {
                            local_state.insert(cid, val);
                        }
                        continue;
                    }

                    let mut changed = false;
                    let mut new_ver = 0u64;
                    {
                        let mut guard = self.shared.lock().unwrap();
                        for (cid, val) in pairs {
                            if !IGNORED_JITTER_CIDS.contains(&cid)
                                && guard.state.get(&cid).copied() != Some(val)
                            {
                                guard.state.insert(cid, val);
                                changed = true;
                            }
                        }
                        if changed {
                            guard.version += 1;
                            new_ver = guard.version;
                        }
                    }
                    if changed {
                        let _ = self.tx_ver.send(new_ver);
                    }
                }
                Ok(())
            })();

            if let Err(err) = res {
                if self.reconnect_gen.load(Ordering::SeqCst) == gen {
                    let new_ver = {
                        let mut guard = self.shared.lock().unwrap();
                        guard.connected = false;
                        guard.rt_port = None;
                        guard.error = Some(err);
                        guard.version += 1;
                        guard.version
                    };
                    let _ = self.tx_ver.send(new_ver);
                    for _ in 0..10 {
                        if self.stop.load(Ordering::SeqCst)
                            || self.reconnect_gen.load(Ordering::SeqCst) != gen
                        {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        }
    }

    fn build_snapshot_locked(&self, guard: &SharedState) -> Value {
        let s = &guard.state;
        let fw = *s.get(&0x00000003).unwrap_or(&0);
        let fw_str = if fw != 0 {
            format!(
                "{}.{}.{}.{}",
                (fw >> 24) & 0xFF,
                (fw >> 16) & 0xFF,
                (fw >> 8) & 0xFF,
                fw & 0xFF
            )
        } else {
            "--".to_string()
        };

        let mut procamp = Vec::with_capacity(4);
        for i in 0..4u32 {
            let base = 0x00030000 | (i << 4);
            procamp.push(json!({
                "input": i + 1,
                "black": get_f(s, base + 0, 0.0),
                "chroma": get_f(s, base + 1, 1.0),
                "white": get_f(s, base + 2, 100.0),
                "freeze": *s.get(&(base + 5)).unwrap_or(&0),
                "frame_mode": *s.get(&(base + 6)).unwrap_or(&0),
                "remap": *s.get(&(base + 7)).unwrap_or(&(i + 1)),
            }));
        }

        let tally: Vec<u32> = (0..5u32)
            .map(|i| *s.get(&(0x0000000A + i)).unwrap_or(&0))
            .collect();

        json!({
            "connected": guard.connected,
            "ip": self.get_ip(),
            "rt_port": guard.rt_port,
            "cmd_port": guard.rt_port.map(|p| p + 1),
            "fw_version": fw_str,
            "version": guard.version,
            "error": guard.error,
            "pgm": *s.get(&0x00020056).unwrap_or(&1),
            "pvw": *s.get(&0x00020057).unwrap_or(&1),
            "trans_type": *s.get(&0x00020058).unwrap_or(&0),
            "trans_bg": *s.get(&0x0002004F).unwrap_or(&1),
            "wipe_pattern": *s.get(&0x00020000).unwrap_or(&1),
            "wipe_rev": *s.get(&0x00020054).unwrap_or(&0),
            "user_mem": *s.get(&0x00080000).unwrap_or(&1),
            "still_num": *s.get(&0x000A0000).unwrap_or(&1),
            "tbar": get_f(s, 0x00020001, 0.0),
            "transitioning": *s.get(&0x0000001F).unwrap_or(&1) == 2,
            "rates": {
                "me": *s.get(&0x00070003).unwrap_or(&29),
                "dsk": *s.get(&0x00070008).unwrap_or(&15),
                "ftb": *s.get(&0x0007000D).unwrap_or(&60),
            },
            "tally": tally,
            "wipe": {
                "pattern": *s.get(&0x00020000).unwrap_or(&1),
                "rev": *s.get(&0x00020054).unwrap_or(&0),
                "pos_x": get_f(s, 0x00020002, 0.0),
                "pos_y": get_f(s, 0x00020003, 0.0),
                "soft": get_f(s, 0x00020005, 0.0),
                "width": get_f(s, 0x00020008, 1.0),
                "border_en": *s.get(&0x00020009).unwrap_or(&1),
                "border_hue": get_f(s, 0x0002000A, 0.0),
                "border_sat": get_f(s, 0x0002000B, 80.0),
                "border_luma": get_f(s, 0x0002000C, 100.0),
                "shade_hue": get_f(s, 0x0002000E, 0.0),
                "shade_sat": get_f(s, 0x0002000F, 80.0),
                "shade_luma": get_f(s, 0x00020010, 100.0),
                "matte_hue": get_f(s, 0x00020082, 0.0),
                "matte_sat": get_f(s, 0x00020083, 80.0),
                "matte_luma": get_f(s, 0x00020084, 100.0),
            },
            "keys": {
                "k1": *s.get(&0x00020050).unwrap_or(&0),
                "k1_lamp": *s.get(&0x00000021).unwrap_or(&0),
                "k1_on": *s.get(&0x00020013).unwrap_or(&0),
                "k1_src": *s.get(&0x00020014).unwrap_or(&1),
                "k1_fill": *s.get(&0x00020015).unwrap_or(&0),
                "k1_opac": get_f(s, 0x00020016, 100.0),
                "k1_lift": get_f(s, 0x00020017, 0.0),
                "k1_gain": get_f(s, 0x00020018, 1.0),
                "k1_mode": *s.get(&0x00020019).unwrap_or(&2),
                "k1_ck_hue": get_f(s, 0x00020021, 110.0),
                "k1_ck_luma": get_f(s, 0x00020023, 80.0),
                "k1_ck_acc": get_f(s, 0x00020024, 160.0),
                "k1_ck_bg": get_f(s, 0x00020025, 20.0),
                "k1_ck_fg": get_f(s, 0x00020026, 10.0),
                "k1_ck_cacc": get_f(s, 0x00020027, 160.0),
                "k1_ck_sup": get_f(s, 0x00020028, 3.0),
                "k1_ck_bg_sup": *s.get(&0x0002002B).unwrap_or(&0),
                "k1_mask": [
                    get_f(s, 0x0002002C, 0.0),
                    get_f(s, 0x0002002D, 0.0),
                    get_f(s, 0x0002002E, 0.0),
                    get_f(s, 0x0002002F, 0.0),
                ],
                "k1_mask_en": *s.get(&0x00020030).unwrap_or(&0),
                "k2": *s.get(&0x00020051).unwrap_or(&0),
                "k2_lamp": *s.get(&0x00000023).unwrap_or(&0),
                "k2_on": *s.get(&0x00020031).unwrap_or(&0),
                "k2_src": *s.get(&0x00020032).unwrap_or(&5),
                "k2_opac": get_f(s, 0x00020034, 100.0),
                "k2_lift": get_f(s, 0x00020035, 0.0),
                "k2_gain": get_f(s, 0x00020036, 1.0),
                "k2_mode": *s.get(&0x00020037).unwrap_or(&3),
                "k3": *s.get(&0x0002005B).unwrap_or(&0),
                "k3_lamp": *s.get(&0x00000024).unwrap_or(&0),
            },
            "pip": {
                "src": *s.get(&0x00020089).unwrap_or(&5),
                "x": get_f(s, 0x0002008F, 0.2),
                "y": get_f(s, 0x00020090, 0.1),
                "scale_x": get_f(s, 0x00020093, 1.0),
                "scale_y": get_f(s, 0x00020094, 1.0),
                "size": get_f(s, 0x00020095, 0.4),
                "crop_size": get_f(s, 0x00020096, 0.0),
                "crop": [
                    get_f(s, 0x00020097, 0.0),
                    get_f(s, 0x00020098, 0.0),
                    get_f(s, 0x00020099, 0.0),
                    get_f(s, 0x0002009A, 0.0),
                ],
                "border_size": get_f(s, 0x0002009C, 0.0),
                "border_hue": get_f(s, 0x000200A3, 0.0),
                "border_sat": get_f(s, 0x000200A4, 80.0),
                "border_luma": get_f(s, 0x000200A5, 100.0),
            },
            "logo": {
                "on": *s.get(&0x0002005B).unwrap_or(&0),
                "pvw": *s.get(&0x00020052).unwrap_or(&0),
                "mode": *s.get(&0x0002005C).unwrap_or(&1),
                "src": *s.get(&0x0002005D).unwrap_or(&2),
                "opac": get_f(s, 0x0002005E, 100.0),
                "lift": get_f(s, 0x0002005F, 0.0),
                "gain": get_f(s, 0x00020060, 1.0),
                "mask": [
                    get_f(s, 0x00020068, 0.0),
                    get_f(s, 0x00020069, 0.0),
                    get_f(s, 0x0002006A, 0.0),
                    get_f(s, 0x0002006B, 0.0),
                ],
                "mask_en": *s.get(&0x0002006C).unwrap_or(&0),
            },
            "procamp": procamp,
            "outputs": {
                "hdmi1": *s.get(&0x0005000F).unwrap_or(&21),
                "sdi1": *s.get(&0x00050010).unwrap_or(&25),
                "aux": *s.get(&0x00050011).unwrap_or(&21),
                "hdmi_1080p": *s.get(&0x00050017).unwrap_or(&1),
                "mv_mode": *s.get(&0x00050004).unwrap_or(&1),
                "mv_main1": *s.get(&0x00050005).unwrap_or(&22),
                "mv_main2": *s.get(&0x00050006).unwrap_or(&21),
                "mv_trans_lab": *s.get(&0x00050009).unwrap_or(&0),
                "mv_autonum": *s.get(&0x0005000A).unwrap_or(&0),
                "mv_label_inf": *s.get(&0x0005000B).unwrap_or(&0),
                "tally_mode": *s.get(&0x00050018).unwrap_or(&0),
            },
            "audio": {
                "src": *s.get(&0x00060000).unwrap_or(&0),
                "mode": *s.get(&0x00060002).unwrap_or(&2),
                "level": *s.get(&0x00060003).unwrap_or(&0),
                "sdi1_en": *s.get(&0x00060004).unwrap_or(&1),
                "sdi2_en": *s.get(&0x00060005).unwrap_or(&1),
                "hdmi_en": *s.get(&0x00060006).unwrap_or(&1),
            },
            "system": {
                "standard": *s.get(&0x00010000).unwrap_or(&2),
                "use_static_ip": *s.get(&0x00010006).unwrap_or(&0),
                "ip": u32_to_ip(*s.get(&0x00010007).unwrap_or(&0)),
                "netmask": u32_to_ip(*s.get(&0x00010008).unwrap_or(&0)),
                "gateway": u32_to_ip(*s.get(&0x00010009).unwrap_or(&0)),
                "auto_save": *s.get(&0x00010012).unwrap_or(&1),
                "free_space": *s.get(&0x00000028).unwrap_or(&0),
                "remap_enable": *s.get(&0x00040002).unwrap_or(&1),
                "ftb_enable": *s.get(&0x0002008C).unwrap_or(&0),
                "dsk_running": *s.get(&0x00070007).unwrap_or(&0) == 2,
                "ftb_running": *s.get(&0x0007000C).unwrap_or(&0) == 2,
            },
            "still_ctrl": {
                "slot": *s.get(&0x000A0000).unwrap_or(&1),
                "buf_src": *s.get(&0x000A0001).unwrap_or(&4),
                "action": *s.get(&0x000A0002).unwrap_or(&0),
            },
            "clip_ctrl": {
                "slot": *s.get(&0x000D0000).unwrap_or(&11),
                "cur_frame": *s.get(&0x000D0006).unwrap_or(&0) & 0xFFFF,
                "total_frames": *s.get(&0x000D0006).unwrap_or(&0) >> 16,
            },
            "stills_present": decode_bitmask(s, 0x0B),
            "usermems_present": decode_bitmask(s, 0x09),
            "clips_present": decode_bitmask(s, 0x0E),
        })
    }

    pub fn get_snapshot(&self) -> Value {
        let guard = self.shared.lock().unwrap();
        self.build_snapshot_locked(&guard)
    }

    pub fn get_cmd_port(&self) -> Option<u16> {
        self.shared.lock().unwrap().rt_port.map(|p| p + 1)
    }

    pub fn get_all_controls(&self) -> Vec<Value> {
        let guard = self.shared.lock().unwrap();
        guard
            .state
            .iter()
            .map(|(&cid, &v)| {
                let f = u32_to_float(v);
                let f_str = if (0x38000000..=0x4F000000).contains(&v) && f.is_finite() {
                    format!("{f:.4}")
                } else {
                    String::new()
                };
                json!({
                    "sec": cid >> 16,
                    "ctrl": cid & 0xFFFF,
                    "cid": format!("0x{cid:08x}"),
                    "value": v,
                    "hex": format!("0x{v:08x}"),
                    "float": f_str,
                })
            })
            .collect()
    }

    pub fn send_pairs(&self, pairs: Vec<(u32, u32)>) -> Result<(), String> {
        let new_ver = {
            let mut guard = self.shared.lock().unwrap();
            if !guard.connected {
                return Err("SE-650 not connected".to_string());
            }
            for &(cid, val) in &pairs {
                guard.outbox.push((cid, val));
                guard.state.insert(cid, val);
            }
            guard.version += 1;
            guard.version
        };
        let _ = self.tx_ver.send(new_ver);
        Ok(())
    }

    pub fn set_batch(&self, items: Vec<BatchItem>) -> Result<(), String> {
        let mut pairs = Vec::with_capacity(items.len());
        for item in items {
            let cid = parse_json_u32(&item.cid)?;
            let u32_val = if item.is_float {
                float_to_u32(parse_json_f64(&item.value)? as f32)
            } else {
                parse_json_u32(&item.value)?
            };
            pairs.push((cid, u32_val));
        }
        if !pairs.is_empty() {
            self.send_pairs(pairs)?;
        }
        Ok(())
    }

    pub fn set_pgm(&self, inp: u32) -> Result<(), String> {
        self.send_pairs(vec![(0x00020056, inp)])
    }

    pub fn set_pvw(&self, inp: u32) -> Result<(), String> {
        self.send_pairs(vec![(0x00020057, inp)])
    }

    pub fn set_trans_type(&self, mode: u32) -> Result<(), String> {
        self.send_pairs(vec![(0x00020058, mode)])
    }

    pub fn set_wipe_pattern(&self, pat: u32) -> Result<(), String> {
        self.send_pairs(vec![(0x00020000, pat)])
    }

    pub fn recall_user_mem(&self, slot: u32) -> Result<(), String> {
        self.send_pairs(vec![(0x00080000, slot), (0x00080003, 1)])
    }

    pub fn user_mem_action(&self, slot: u32, action: u32) -> Result<(), String> {
        self.send_pairs(vec![(0x00080000, slot), (0x00080003, action)])
    }

    pub fn still_action(&self, slot: u32, action: u32, buf_src: Option<u32>) -> Result<(), String> {
        let mut pairs = vec![(0x000A0000, slot)];
        if let Some(bs) = buf_src {
            pairs.push((0x000A0001, bs));
        }
        pairs.push((0x000A0002, action));
        self.send_pairs(pairs)
    }

    pub fn set_tbar(&self, value: f64) -> Result<(), String> {
        let clamped = value.clamp(0.0, 100.0) as f32;
        self.send_pairs(vec![(0x00020001, float_to_u32(clamped))])
    }

    pub fn trigger_auto(&self) -> Result<(), String> {
        let running = {
            let guard = self.shared.lock().unwrap();
            *guard.state.get(&0x00070002).unwrap_or(&0) == 2
        };
        self.send_pairs(vec![(0x00070000, if running { 0 } else { 1 })])
    }

    pub fn auto_mix_to(&self, inp: u32) -> Result<Value, String> {
        if inp > 5 {
            return Err(format!("input must be 0..5, got {inp}"));
        }
        let (cur_pgm, cur_pvw, cur_tt, cur_bg, running) = {
            let guard = self.shared.lock().unwrap();
            (
                guard.state.get(&0x00020056).copied(),
                guard.state.get(&0x00020057).copied(),
                *guard.state.get(&0x00020058).unwrap_or(&0),
                *guard.state.get(&0x0002004F).unwrap_or(&1),
                *guard.state.get(&0x00070002).unwrap_or(&0) == 2,
            )
        };
        if running {
            return Ok(json!({"ok": true, "skipped": "running", "input": inp}));
        }
        if cur_pgm == Some(inp) {
            return Ok(json!({"ok": true, "skipped": "already_on_pgm", "input": inp}));
        }
        let mut prep_pairs = Vec::new();
        if cur_pvw != Some(inp) {
            prep_pairs.push((0x00020057, inp));
        }
        if cur_tt != 0 {
            prep_pairs.push((0x00020058, 0));
        }
        if cur_bg == 0 {
            prep_pairs.push((0x0002004F, 1));
        }
        let prepped = !prep_pairs.is_empty();
        if prepped {
            self.send_pairs(prep_pairs)?;
            std::thread::sleep(Duration::from_millis(60));
        }
        self.send_pairs(vec![(0x00070000, 1)])?;
        Ok(json!({"ok": true, "input": inp, "prepped": prepped}))
    }

    pub fn trigger_cut(&self) -> Result<(), String> {
        self.send_pairs(vec![(0x00070000, 5)])
    }

    pub fn trigger_dsk_auto(&self) -> Result<(), String> {
        let (running, dsk1_pvw, dsk2_pvw) = {
            let guard = self.shared.lock().unwrap();
            (
                *guard.state.get(&0x00070007).unwrap_or(&0) == 2,
                *guard.state.get(&0x00020052).unwrap_or(&0),
                *guard.state.get(&0x00020053).unwrap_or(&0),
            )
        };
        let mut pairs = Vec::new();
        if running {
            pairs.push((0x00070005, 0));
        } else {
            if dsk1_pvw == 0 && dsk2_pvw == 0 {
                pairs.push((0x00020052, 1));
            }
            pairs.push((0x00070005, 1));
        }
        self.send_pairs(pairs)
    }

    pub fn trigger_dsk_cut(&self) -> Result<(), String> {
        self.send_pairs(vec![(0x00070005, 5)])
    }

    pub fn trigger_ftb(&self) -> Result<(), String> {
        let running = {
            let guard = self.shared.lock().unwrap();
            *guard.state.get(&0x0007000C).unwrap_or(&0) == 2
        };
        if running {
            self.send_pairs(vec![(0x0007000A, 0)])
        } else {
            self.send_pairs(vec![(0x0002008C, 1), (0x0007000A, 1)])
        }
    }

    pub fn set_procamp(
        &self,
        inp: u32,
        black: Option<f64>,
        chroma: Option<f64>,
        white: Option<f64>,
        freeze: Option<u32>,
        frame_mode: Option<u32>,
        remap: Option<u32>,
    ) -> Result<(), String> {
        let base = 0x00030000 | ((inp - 1) << 4);
        let mut pairs = Vec::new();
        if let Some(v) = black {
            pairs.push((base + 0, float_to_u32(v as f32)));
        }
        if let Some(v) = chroma {
            pairs.push((base + 1, float_to_u32(v as f32)));
        }
        if let Some(v) = white {
            pairs.push((base + 2, float_to_u32(v as f32)));
        }
        if let Some(v) = freeze {
            pairs.push((base + 5, v));
        }
        if let Some(v) = frame_mode {
            pairs.push((base + 6, v));
        }
        if let Some(v) = remap {
            pairs.push((base + 7, v));
        }
        if !pairs.is_empty() {
            self.send_pairs(pairs)?;
        }
        Ok(())
    }

    pub fn set_raw(&self, cid: u32, val: u32) -> Result<(), String> {
        self.send_pairs(vec![(cid, val)])
    }

    pub fn get_ftb_enable(&self) -> u32 {
        let guard = self.shared.lock().unwrap();
        *guard.state.get(&0x0002008C).unwrap_or(&0)
    }
}
