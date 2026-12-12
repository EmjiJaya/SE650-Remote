"""Thread-safe DVIP Command Port client for Datavideo SE-650 (Port rt_port + 1).

Implements SwitcherImageImEx_v0.9.7.6 command protocol:
  - Still Store / Load / Mini-Pic / Name (cmd 2, 3, 4, 5, 6, 8, 11, 12)
  - User Memory .mem Get / Store & Parser (cmd 13, 14)
  - Stream Start / Stop (cmd 15)
  - Input Names Get / Store (cmd 18)
  - Chroma Keyer Auto (cmd 20 / 0x14) & OSD Menu Command (cmd 21 / 0x15)
  - UDP Switcher Discovery (port 5002 ETH_REQ)
"""

from __future__ import annotations

import socket
import struct
import threading
import time
from typing import Any, Callable


def parse_user_mem(raw: bytes) -> dict[str, Any]:
    """Parse 20-byte header + N*8-byte (full_cid, value) pairs from a dvXXX.mem file."""
    if len(raw) < 20 or (len(raw) - 20) % 8 != 0:
        raise ValueError(f"Invalid .mem size {len(raw)} (expected 20 + N*8 bytes)")
    fmt_ver, h1, h2, h3, fw_ver = struct.unpack_from("<5I", raw, 0)
    fw_str = f"{(fw_ver >> 24) & 0xFF}.{(fw_ver >> 16) & 0xFF}.{(fw_ver >> 8) & 0xFF}.{fw_ver & 0xFF}"
    pair_count = (len(raw) - 20) // 8
    sections: dict[str, int] = {}
    reg: dict[int, int] = {}
    for i in range(pair_count):
        cid, val = struct.unpack_from("<II", raw, 20 + i * 8)
        skey = f"S{cid >> 16:02d}"
        sections[skey] = sections.get(skey, 0) + 1
        reg[cid] = val
    return {
        "bytes": len(raw),
        "format_ver": fmt_ver,
        "header_hex": [f"0x{h1:08x}", f"0x{h2:08x}", f"0x{h3:08x}"],
        "fw_version": fw_str,
        "fw_hex": f"0x{fw_ver:08x}",
        "pair_count": pair_count,
        "sections": dict(sorted(sections.items())),
        "summary": {
            "standard": reg.get(0x00010000),
            "pgm": reg.get(0x00020056),
            "pvw": reg.get(0x00020057),
            "trans_type": reg.get(0x00020058),
            "wipe_pattern": reg.get(0x00020000),
            "me_rate": reg.get(0x00070003),
            "hdmi1": reg.get(0x0005000F),
            "sdi1": reg.get(0x00050010),
            "audio_mode": reg.get(0x00060002),
            "audio_src": reg.get(0x00060000),
        },
    }


def discover_switchers(timeout: float = 1.5, target_ip: str | None = None) -> list[dict[str, Any]]:
    """Broadcast ETH_REQ to UDP port 5002 and parse 47-byte replies from SE-650/700/1200 units."""
    pkt = b"\x00\x0b\x80\x00ETH_REQ"
    found: dict[str, dict[str, Any]] = {}
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sock.settimeout(timeout)
        sock.sendto(pkt, ("255.255.255.255", 5002))
        if target_ip:
            try:
                sock.sendto(pkt, (target_ip, 5002))
            except OSError:
                pass
        deadline = time.monotonic() + timeout
        while True:
            rem = deadline - time.monotonic()
            if rem <= 0:
                break
            sock.settimeout(rem)
            try:
                data, addr = sock.recvfrom(1024)
            except socket.timeout:
                break
            except OSError:
                break
            if len(data) != 47:
                continue
            unpacked = struct.unpack(">h2BB15sB6B4B4B4B4B4B", data)
            pkt_len, typecode, cmd, dhcp, host_raw, _res = unpacked[:6]
            if pkt_len != 47 or typecode != 128 or cmd != 0:
                continue
            mac = ":".join(f"{b:02x}" for b in unpacked[6:12])
            ip_s = ".".join(str(b) for b in unpacked[12:16])
            mask_s = ".".join(str(b) for b in unpacked[16:20])
            gw_s = ".".join(str(b) for b in unpacked[20:24])
            dns1 = ".".join(str(b) for b in unpacked[24:28])
            dns2 = ".".join(str(b) for b in unpacked[28:32])
            hostname = host_raw.split(b"\x00", 1)[0].decode("ascii", errors="replace")
            found[ip_s] = {
                "hostname": hostname,
                "dhcp": bool(dhcp),
                "mac": mac,
                "ip": ip_s,
                "netmask": mask_s,
                "gateway": gw_s,
                "dns1": dns1,
                "dns2": dns2,
                "from": addr[0],
            }
    return list(found.values())


def _recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("Command connection closed by SE-650")
        buf.extend(chunk)
    return bytes(buf)


class SE650CommandClient:
    """Thread-safe persistent Command Port client with automatic channel allocation and retry."""

    def __init__(
        self,
        ip: str = "10.10.10.92",
        alloc_port: int = 5009,
        timeout: float = 8.0,
        cmd_port_getter: Callable[[], int | None] | None = None,
    ) -> None:
        self.ip = ip
        self.alloc_port = alloc_port
        self.timeout = timeout
        self._cmd_port_getter = cmd_port_getter
        self._lock = threading.Lock()
        self._sock: socket.socket | None = None
        self._cmd_port: int | None = None

    def close(self) -> None:
        with self._lock:
            self._close_locked()

    def _close_locked(self) -> None:
        if self._sock is not None:
            try:
                self._sock.close()
            except OSError:
                pass
            self._sock = None
        self._cmd_port = None

    def _ensure_connected_locked(self) -> socket.socket:
        if self._sock is not None:
            return self._sock

        cmd_port = self._cmd_port_getter() if self._cmd_port_getter else None
        if not cmd_port or int(cmd_port) < 5000:
            with socket.create_connection((self.ip, self.alloc_port), timeout=4.0) as alloc:
                alloc.sendall(struct.pack("<II", 8, 0x55AA0001))
                rlen, rval = struct.unpack("<II", _recv_exact(alloc, 8))
            if rlen != 8 or (rval >> 16) != 0xAA55:
                raise RuntimeError(f"Unexpected DVIP allocator reply: len={rlen}, val=0x{rval:08x}")
            cmd_port = (rval & 0xFFFF) + 1

        cmd_port = int(cmd_port)
        sock = socket.create_connection((self.ip, cmd_port), timeout=self.timeout)
        sock.settimeout(self.timeout)
        self._sock = sock
        self._cmd_port = cmd_port
        return sock

    def _exchange_locked(self, cmd_id: int, *words: int, raw: bytes = b"") -> tuple[int, bytes]:
        """Send one framed command packet and return (total_len, packet_body_after_length)."""
        body = struct.pack("<I" + "I" * len(words), cmd_id, *words) + raw
        pkt = struct.pack("<I", 4 + len(body)) + body

        last_exc: Exception | None = None
        for attempt in range(2):
            try:
                sock = self._ensure_connected_locked()
                sock.sendall(pkt)
                rlen = struct.unpack("<I", _recv_exact(sock, 4))[0]
                if rlen < 4 or rlen > 8_388_608:
                    raise ValueError(f"Invalid command reply length: {rlen}")
                rest = _recv_exact(sock, rlen - 4)
                return rlen, rest
            except (OSError, EOFError, ValueError) as exc:
                last_exc = exc
                self._close_locked()
                if attempt == 0:
                    time.sleep(0.1)
                    continue
        raise RuntimeError(f"Command {cmd_id} failed on {self.ip}: {last_exc}")

    def _txn_step(self, sock: socket.socket, cmd_id: int, *words: int, raw: bytes = b"") -> tuple[int, bytes]:
        """Send one step inside a multi-packet command transaction (no silent mid-transaction reconnect)."""
        body = struct.pack("<I" + "I" * len(words), cmd_id, *words) + raw
        pkt = struct.pack("<I", 4 + len(body)) + body
        sock.sendall(pkt)
        rlen = struct.unpack("<I", _recv_exact(sock, 4))[0]
        if rlen < 4 or rlen > 8_388_608:
            raise ValueError(f"Invalid command reply length: {rlen}")
        rest = _recv_exact(sock, rlen - 4)
        return rlen, rest

    def get_name(self, file_type: int, slot: int) -> str:
        """Read UTF-16LE name (file_type: 0=UserMem, 1=Still, 2=Clip)."""
        with self._lock:
            _, rest = self._exchange_locked(0x0B, file_type, slot)
            if len(rest) < 8:
                return ""
            ok = struct.unpack_from("<I", rest, 0)[0]
            cnt = rest[4]
            if not ok or cnt == 0:
                return ""
            end = min(len(rest), 8 + cnt * 2)
            return rest[8:end].decode("utf-16le", errors="ignore").rstrip("\x00")

    def set_name(self, file_type: int, slot: int, name: str) -> None:
        """Write UTF-16LE name (max 12 chars; empty string clears custom name)."""
        clean = (name or "")[:12]
        cnt = len(clean)
        utf16 = clean.encode("utf-16le")
        # Pad payload to at least 32 bytes cleanly aligned to 4 bytes
        padded_len = max(24, ((len(utf16) + 3) // 4) * 4)
        payload = utf16.ljust(padded_len, b"\x00")
        with self._lock:
            self._exchange_locked(0x0C, file_type, slot, cnt, raw=payload)

    def get_mini_pic(self, file_type: int, slot: int) -> bytes:
        """Read 20,736-byte 96x54 .mini RGB32 thumbnail (file_type: 1=Still, 2=Clip)."""
        with self._lock:
            rlen, rest = self._exchange_locked(8, file_type, slot)
            if len(rest) < 8 + 0x5100:
                raise RuntimeError(f"Mini-pic missing/empty for type={file_type} slot={slot} (rlen={rlen})")
            ok = struct.unpack_from("<I", rest, 0)[0]
            if not ok:
                raise RuntimeError(f"Mini-pic read rejected for type={file_type} slot={slot}")
            return rest[8 : 8 + 0x5100]

    def store_mini_pic(self, file_type: int, slot: int, data: bytes) -> None:
        """Upload 20,736-byte .mini thumbnail (FUN_0042a6b0)."""
        if len(data) != 0x5100:
            raise ValueError(f"Mini-pic must be exactly {0x5100} bytes, got {len(data)}")
        with self._lock:
            sock = self._ensure_connected_locked()
            try:
                _, rest = self._txn_step(sock, 3, file_type, slot, 1)
                if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                    raise RuntimeError(f"Mini-pic open write rejected for type={file_type} slot={slot}")

                chunk_idx = 0
                off = 0
                while off < len(data):
                    chunk = data[off : off + 4000]
                    _, ack = self._txn_step(sock, 6, len(chunk), chunk_idx, raw=chunk)
                    if len(ack) < 8 or struct.unpack_from("<I", ack, 4)[0] != chunk_idx:
                        raise RuntimeError(f"Mini-pic chunk {chunk_idx} ACK mismatch")
                    off += len(chunk)
                    chunk_idx += 1

                self._txn_step(sock, 4)
            except Exception:
                self._close_locked()
                raise

    def get_still_pic(self, slot: int) -> bytes:
        """Download full 10-bit .pic Still buffer from SE-650 (FUN_0042ab40)."""
        with self._lock:
            sock = self._ensure_connected_locked()
            try:
                _, rest = self._txn_step(sock, 2, slot, 0)
                if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                    raise RuntimeError(f"Still #{slot} tidak tersedia atau ditolak SE-650")

                buf = bytearray()
                while True:
                    _, c_rest = self._txn_step(sock, 5, 4000)
                    if len(c_rest) < 8:
                        break
                    _, csz = struct.unpack_from("<II", c_rest, 0)
                    if csz <= 0:
                        break
                    buf.extend(c_rest[8 : 8 + csz])

                self._txn_step(sock, 4)
                return bytes(buf)
            except Exception:
                self._close_locked()
                raise

    def store_still_pic(self, slot: int, data: bytes) -> None:
        """Upload full 10-bit .pic Still buffer to SE-650 (FUN_0042adb0)."""
        if len(data) < 20:
            raise ValueError("Still .pic data too short")
        with self._lock:
            sock = self._ensure_connected_locked()
            try:
                _, rest = self._txn_step(sock, 2, slot, 1)
                if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                    raise RuntimeError(f"Still #{slot} open write ditolak SE-650")

                chunk_idx = 0
                off = 0
                while off < len(data):
                    chunk = data[off : off + 0x4000]
                    _, ack = self._txn_step(sock, 6, len(chunk), chunk_idx, raw=chunk)
                    if len(ack) < 8 or struct.unpack_from("<I", ack, 4)[0] != chunk_idx:
                        raise RuntimeError(f"Still #{slot} chunk {chunk_idx} ACK mismatch")
                    off += len(chunk)
                    chunk_idx += 1

                time.sleep(0.05)  # SwitcherImageImEx QThread::msleep(50) before commit
                self._txn_step(sock, 4)
            except Exception:
                self._close_locked()
                raise

    def get_user_mem(self, slot: int) -> bytes:
        """Download User Memory .mem file (FUN_0042a350)."""
        with self._lock:
            rlen, rest = self._exchange_locked(0x0D, slot)
            if len(rest) < 4:
                raise RuntimeError(f"Empty response for User Memory #{slot}")
            ok = struct.unpack_from("<I", rest, 0)[0]
            if not ok or rlen <= 8:
                raise RuntimeError(f"User Memory #{slot} kosong atau tidak tersedia")
            return rest[4:]

    def store_user_mem(self, slot: int, data: bytes) -> None:
        """Upload User Memory .mem file (FUN_0042a430)."""
        if not data:
            raise ValueError("Empty .mem data")
        with self._lock:
            _, rest = self._exchange_locked(0x0E, slot, raw=data)
            if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                raise RuntimeError(f"Store User Memory #{slot} ditolak SE-650")

    def get_input_names(self, idx: int = 0) -> list[str]:
        """Download 576-byte (16 x 36B UTF-16LE) input_names.mem via cmd=18/5/4."""
        with self._lock:
            sock = self._ensure_connected_locked()
            try:
                _, rest = self._txn_step(sock, 18, int(idx), 0)
                if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                    raise RuntimeError(f"get_input_names(idx={idx}) ditolak SE-650")
                buf = bytearray()
                while True:
                    _, c_rest = self._txn_step(sock, 5, 4000)
                    if len(c_rest) < 8:
                        break
                    ok, csz = struct.unpack_from("<II", c_rest, 0)
                    if not ok or csz <= 0:
                        break
                    buf.extend(c_rest[8 : 8 + csz])
                self._txn_step(sock, 4)
            except Exception:
                self._close_locked()
                raise

        names: list[str] = []
        for i in range(min(16, len(buf) // 36)):
            rec = buf[i * 36 : (i + 1) * 36]
            cnt = struct.unpack_from("<I", rec, 0)[0]
            if cnt == 0:
                names.append("")
                continue
            n = min(16, cnt)
            text = bytes(rec[4 : 4 + n * 2]).decode("utf-16le", errors="ignore").split("\x00", 1)[0].rstrip()
            names.append(text)
        return names

    def store_input_names(self, names: list[str], idx: int = 0) -> None:
        """Upload 576-byte (16 x 36B UTF-16LE) input_names.mem via cmd=18/6/4."""
        payload = bytearray()
        for i in range(16):
            raw_str = (names[i] if i < len(names) else f"Input {i + 1}")[:16]
            char_units = len(raw_str)
            utf16 = raw_str.encode("utf-16le").ljust(32, b"\x00")[:32]
            payload.extend(struct.pack("<I", char_units))
            payload.extend(utf16)

        with self._lock:
            sock = self._ensure_connected_locked()
            try:
                _, rest = self._txn_step(sock, 18, int(idx), 1)
                if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                    raise RuntimeError(f"store_input_names(idx={idx}) open write ditolak")
                _, ack = self._txn_step(sock, 6, len(payload), 0, raw=bytes(payload))
                if len(ack) < 8 or struct.unpack_from("<I", ack, 4)[0] != 0:
                    raise RuntimeError("store_input_names chunk 0 ACK mismatch")
                self._txn_step(sock, 4)
            except Exception:
                self._close_locked()
                raise

    def chroma_keyer_auto(self, keyer_idx: int = 0) -> None:
        """Trigger automatic Chroma Key color sampling on Key 1 (0) or Key 2 (1) via cmd=20."""
        idx = 1 if int(keyer_idx) == 1 else 0
        with self._lock:
            self._exchange_locked(20, idx)

    def send_menu_command(self, menu_cmd: int) -> None:
        """Send OSD menu command ID directly to merlin1_processor via cmd=21."""
        with self._lock:
            self._exchange_locked(21, int(menu_cmd))

    def stream_control(self, start: bool) -> None:
        """Start or stop merlin_streamer MJPEG daemon via cmd=15."""
        with self._lock:
            self._exchange_locked(15, 1 if start else 2, 0)

    def get_live_input_name(self, inp: int) -> str:
        """Read live Multiviewer/OSD RAM name for 1-based input index (cmd=9 -> 0x045ac0)."""
        inp_i = int(inp)
        if not 1 <= inp_i <= 4:
            raise ValueError(f"SE-650 live input index must be 1..4, got {inp_i}")
        with self._lock:
            _, rest = self._exchange_locked(9, inp_i)
            if len(rest) < 8:
                return ""
            ok, cnt = struct.unpack_from("<II", rest, 0)
            if ok == 0 or cnt <= 0:
                return ""
            end = min(len(rest), 8 + cnt * 2)
            return rest[8:end].decode("utf-16le", errors="ignore").rstrip("\x00 ")

    def get_all_live_input_names(self, count: int = 4) -> list[str]:
        """Read live Multiviewer/OSD RAM names for 1..count inputs."""
        limit = max(1, min(4, int(count)))
        return [self.get_live_input_name(i) for i in range(1, limit + 1)]

    def set_live_input_name(self, inp: int, name: str) -> None:
        """Update live Multiviewer/OSD RAM name for 1-based input index (cmd=10 -> 0x04593c)."""
        inp_i = int(inp)
        if not 1 <= inp_i <= 4:
            raise ValueError(f"SE-650 live input index must be 1..4, got {inp_i}")
        clean = (name or "").strip()[:15]
        cnt = len(clean)
        utf16 = clean.encode("utf-16le")
        padded_len = max(4, ((len(utf16) + 3) // 4) * 4)
        payload = utf16.ljust(padded_len, b"\x00")
        with self._lock:
            _, rest = self._exchange_locked(10, inp_i, cnt, raw=payload)
            if len(rest) < 4 or struct.unpack_from("<I", rest, 0)[0] == 0:
                raise RuntimeError(f"set_live_input_name(inp={inp_i}) ditolak SE-650")
