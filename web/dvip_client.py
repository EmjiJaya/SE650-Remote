"""Persistent background DVIP client for Datavideo SE-650."""

import math
import socket
import struct
import threading
import time
from typing import Any


def _recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("Connection closed by SE-650")
        buf.extend(chunk)
    return bytes(buf)


def _recv_packet(sock: socket.socket) -> tuple[int, list[tuple[int, int]]]:
    hdr = _recv_exact(sock, 4)
    total_len = struct.unpack("<I", hdr)[0]
    if total_len < 8 or total_len > 1_048_576:
        raise ValueError(f"Invalid DVIP packet length: {total_len}")
    rest = _recv_exact(sock, total_len - 4)
    flags = struct.unpack_from("<I", rest, 0)[0]
    pairs: list[tuple[int, int]] = []
    for off in range(4, len(rest) - 7, 8):
        cid, val = struct.unpack_from("<II", rest, off)
        pairs.append((cid, val))
    return flags, pairs


def float_to_u32(val: float) -> int:
    return struct.unpack("<I", struct.pack("<f", val))[0]


def u32_to_float(val: int) -> float:
    return struct.unpack("<f", struct.pack("<I", val))[0]


def _f(s: dict[int, int], cid: int, default: float = 0.0) -> float:
    if cid not in s:
        return default
    val = u32_to_float(s[cid])
    if not math.isfinite(val):
        return default
    return round(val, 2)


def _u32_to_ip(val: int) -> str:
    return f"{(val >> 24) & 0xFF}.{(val >> 16) & 0xFF}.{(val >> 8) & 0xFF}.{val & 0xFF}"


def _decode_bitmask(s: dict[int, int], section: int, words: int = 32) -> list[int]:
    slots: list[int] = []
    base = section << 16
    for w in range(words):
        mask = s.get(base | w, 0)
        if not mask:
            continue
        for b in range(32):
            if (mask >> b) & 1:
                slots.append(w * 32 + b)
    return slots


class SE650Client:
    """Thread-safe persistent DVIP connection with auto-reconnect and SSE notifications."""

    IGNORED_JITTER_CIDS = {0x00020087}

    def __init__(self, ip: str = "10.10.10.92", alloc_port: int = 5009) -> None:
        self.ip = ip
        self.alloc_port = alloc_port
        self._lock = threading.Lock()
        self._cond = threading.Condition(self._lock)
        self._stop_event = threading.Event()
        self._thread: threading.Thread | None = None

        self._state: dict[int, int] = {}
        self._outbox: list[tuple[int, int]] = []
        self._connected = False
        self._rt_port: int | None = None
        self._error: str | None = None
        self._version = 0

    def start(self) -> None:
        if self._thread is not None and self._thread.is_alive():
            return
        self._stop_event.clear()
        self._thread = threading.Thread(target=self._run_loop, name="se650-dvip", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop_event.set()
        if self._thread is not None:
            self._thread.join(timeout=2.0)

    def _allocate_rt_port(self) -> int:
        with socket.create_connection((self.ip, self.alloc_port), timeout=3.0) as sock:
            sock.sendall(struct.pack("<II", 8, 0x55AA0001))
            resp = _recv_exact(sock, 8)
        rlen, rval = struct.unpack("<II", resp)
        if rlen != 8 or (rval >> 16) != 0xAA55:
            raise RuntimeError(f"Unexpected allocator response: len={rlen}, val=0x{rval:08x}")
        return rval & 0xFFFF

    def _run_loop(self) -> None:
        while not self._stop_event.is_set():
            try:
                rt_port = self._allocate_rt_port()
                with socket.create_connection((self.ip, rt_port), timeout=5.0) as sock:
                    sock.settimeout(5.0)
                    synced = False
                    local_state: dict[int, int] = {}
                    while not self._stop_event.is_set():
                        _, pairs = _recv_packet(sock)

                        tx_pairs: list[tuple[int, int]] = []
                        if synced:
                            with self._lock:
                                if self._outbox:
                                    tx_pairs = list(self._outbox)
                                    self._outbox.clear()

                        if tx_pairs:
                            pkt = bytearray(struct.pack("<II", 8 + 8 * len(tx_pairs), 0))
                            for cid, val in tx_pairs:
                                pkt.extend(struct.pack("<II", cid, val))
                            sock.sendall(bytes(pkt))
                        else:
                            sock.sendall(struct.pack("<II", 8, 0))

                        if not pairs:
                            if not synced and local_state:
                                synced = True
                                with self._cond:
                                    self._state = dict(local_state)
                                    self._connected = True
                                    self._rt_port = rt_port
                                    self._error = None
                                    self._version += 1
                                    self._cond.notify_all()
                            continue

                        if not synced:
                            for cid, val in pairs:
                                local_state[cid] = val
                            continue

                        changed = False
                        with self._cond:
                            for cid, val in pairs:
                                if cid not in self.IGNORED_JITTER_CIDS and self._state.get(cid) != val:
                                    self._state[cid] = val
                                    changed = True
                            if changed:
                                self._version += 1
                                self._cond.notify_all()
            except Exception as exc:
                with self._cond:
                    self._connected = False
                    self._rt_port = None
                    self._error = str(exc)
                    self._version += 1
                    self._cond.notify_all()
                if not self._stop_event.is_set():
                    time.sleep(2.0)

    def _build_snapshot_locked(self) -> dict[str, Any]:
        s = self._state
        fw = s.get(0x00000003, 0)
        fw_str = f"{(fw >> 24) & 0xFF}.{(fw >> 16) & 0xFF}.{(fw >> 8) & 0xFF}.{fw & 0xFF}" if fw else "--"

        procamp = []
        for i in range(4):
            base = 0x00030000 | (i << 4)
            procamp.append({
                "input": i + 1,
                "black": _f(s, base + 0, 0.0),
                "chroma": _f(s, base + 1, 1.0),
                "white": _f(s, base + 2, 100.0),
                "freeze": s.get(base + 5, 0),
                "frame_mode": s.get(base + 6, 0),
                "remap": s.get(base + 7, i + 1),
            })

        return {
            "connected": self._connected,
            "ip": self.ip,
            "rt_port": self._rt_port,
            "cmd_port": (self._rt_port + 1) if self._rt_port else None,
            "fw_version": fw_str,
            "version": self._version,
            "error": self._error,
            "pgm": s.get(0x00020056, 1),
            "pvw": s.get(0x00020057, 1),
            "trans_type": s.get(0x00020058, 0),
            "trans_bg": s.get(0x0002004F, 1),
            "wipe_pattern": s.get(0x00020000, 1),
            "wipe_rev": s.get(0x00020054, 0),
            "user_mem": s.get(0x00080000, 1),
            "still_num": s.get(0x000A0000, 1),
            "tbar": _f(s, 0x00020001, 0.0),
            "transitioning": s.get(0x0000001F, 1) == 2,
            "rates": {
                "me": s.get(0x00070003, 29),
                "dsk": s.get(0x00070008, 15),
                "ftb": s.get(0x0007000D, 60),
            },
            "tally": [s.get(0x0000000A + i, 0) for i in range(5)],
            "wipe": {
                "pattern": s.get(0x00020000, 1),
                "rev": s.get(0x00020054, 0),
                "pos_x": _f(s, 0x00020002, 0.0),
                "pos_y": _f(s, 0x00020003, 0.0),
                "soft": _f(s, 0x00020005, 0.0),
                "width": _f(s, 0x00020008, 1.0),
                "border_en": s.get(0x00020009, 1),
                "border_hue": _f(s, 0x0002000A, 0.0),
                "border_sat": _f(s, 0x0002000B, 80.0),
                "border_luma": _f(s, 0x0002000C, 100.0),
                "shade_hue": _f(s, 0x0002000E, 0.0),
                "shade_sat": _f(s, 0x0002000F, 80.0),
                "shade_luma": _f(s, 0x00020010, 100.0),
                "matte_hue": _f(s, 0x00020082, 0.0),
                "matte_sat": _f(s, 0x00020083, 80.0),
                "matte_luma": _f(s, 0x00020084, 100.0),
            },
            "keys": {
                "k1": s.get(0x00020050, 0),
                "k1_lamp": s.get(0x00000021, 0),
                "k1_on": s.get(0x00020013, 0),
                "k1_src": s.get(0x00020014, 1),
                "k1_fill": s.get(0x00020015, 0),
                "k1_opac": _f(s, 0x00020016, 100.0),
                "k1_lift": _f(s, 0x00020017, 0.0),
                "k1_gain": _f(s, 0x00020018, 1.0),
                "k1_mode": s.get(0x00020019, 2),
                "k1_ck_hue": _f(s, 0x00020021, 110.0),
                "k1_ck_luma": _f(s, 0x00020023, 80.0),
                "k1_ck_acc": _f(s, 0x00020024, 160.0),
                "k1_ck_bg": _f(s, 0x00020025, 20.0),
                "k1_ck_fg": _f(s, 0x00020026, 10.0),
                "k1_ck_cacc": _f(s, 0x00020027, 160.0),
                "k1_ck_sup": _f(s, 0x00020028, 3.0),
                "k1_ck_bg_sup": s.get(0x0002002B, 0),
                "k1_mask": [
                    _f(s, 0x0002002C, 0.0),
                    _f(s, 0x0002002D, 0.0),
                    _f(s, 0x0002002E, 0.0),
                    _f(s, 0x0002002F, 0.0),
                ],
                "k1_mask_en": s.get(0x00020030, 0),
                "k2": s.get(0x00020051, 0),
                "k2_lamp": s.get(0x00000023, 0),
                "k2_on": s.get(0x00020031, 0),
                "k2_src": s.get(0x00020032, 5),
                "k2_opac": _f(s, 0x00020034, 100.0),
                "k2_lift": _f(s, 0x00020035, 0.0),
                "k2_gain": _f(s, 0x00020036, 1.0),
                "k2_mode": s.get(0x00020037, 3),
                "k3": s.get(0x0002005B, 0),
                "k3_lamp": s.get(0x00000024, 0),
            },
            "pip": {
                "src": s.get(0x00020089, 5),
                "x": _f(s, 0x0002008F, 0.2),
                "y": _f(s, 0x00020090, 0.1),
                "scale_x": _f(s, 0x00020093, 1.0),
                "scale_y": _f(s, 0x00020094, 1.0),
                "size": _f(s, 0x00020095, 0.4),
                "crop_size": _f(s, 0x00020096, 0.0),
                "crop": [
                    _f(s, 0x00020097, 0.0),
                    _f(s, 0x00020098, 0.0),
                    _f(s, 0x00020099, 0.0),
                    _f(s, 0x0002009A, 0.0),
                ],
                "border_size": _f(s, 0x0002009C, 0.0),
                "border_hue": _f(s, 0x000200A3, 0.0),
                "border_sat": _f(s, 0x000200A4, 80.0),
                "border_luma": _f(s, 0x000200A5, 100.0),
            },
            "logo": {
                "on": s.get(0x0002005B, 0),
                "pvw": s.get(0x00020052, 0),
                "mode": s.get(0x0002005C, 1),
                "src": s.get(0x0002005D, 2),
                "opac": _f(s, 0x0002005E, 100.0),
                "lift": _f(s, 0x0002005F, 0.0),
                "gain": _f(s, 0x00020060, 1.0),
                "mask": [
                    _f(s, 0x00020068, 0.0),
                    _f(s, 0x00020069, 0.0),
                    _f(s, 0x0002006A, 0.0),
                    _f(s, 0x0002006B, 0.0),
                ],
                "mask_en": s.get(0x0002006C, 0),
            },
            "procamp": procamp,
            "outputs": {
                "hdmi1": s.get(0x0005000F, 21),
                "sdi1": s.get(0x00050010, 25),
                "aux": s.get(0x00050011, 21),
                "hdmi_1080p": s.get(0x00050017, 1),
                "mv_mode": s.get(0x00050004, 1),
                "mv_main1": s.get(0x00050005, 22),
                "mv_main2": s.get(0x00050006, 21),
                "mv_trans_lab": s.get(0x00050009, 0),
                "mv_autonum": s.get(0x0005000A, 0),
                "mv_label_inf": s.get(0x0005000B, 0),
                "tally_mode": s.get(0x00050018, 0),
            },
            "audio": {
                "src": s.get(0x00060000, 0),
                "mode": s.get(0x00060002, 2),
                "level": s.get(0x00060003, 0),
                "sdi1_en": s.get(0x00060004, 1),
                "sdi2_en": s.get(0x00060005, 1),
                "hdmi_en": s.get(0x00060006, 1),
            },
            "system": {
                "standard": s.get(0x00010000, 2),
                "use_static_ip": s.get(0x00010006, 0),
                "ip": _u32_to_ip(s.get(0x00010007, 0)),
                "netmask": _u32_to_ip(s.get(0x00010008, 0)),
                "gateway": _u32_to_ip(s.get(0x00010009, 0)),
                "auto_save": s.get(0x00010012, 1),
                "free_space": s.get(0x00000028, 0),
                "remap_enable": s.get(0x00040002, 1),
                "ftb_enable": s.get(0x0002008C, 0),
                "dsk_running": s.get(0x00070007, 0) == 2,
                "ftb_running": s.get(0x0007000C, 0) == 2,
            },
            "still_ctrl": {
                "slot": s.get(0x000A0000, 1),
                "buf_src": s.get(0x000A0001, 4),
                "action": s.get(0x000A0002, 0),
            },
            "clip_ctrl": {
                "slot": s.get(0x000D0000, 11),
                "cur_frame": s.get(0x000D0006, 0) & 0xFFFF,
                "total_frames": s.get(0x000D0006, 0) >> 16,
            },
            "stills_present": _decode_bitmask(s, 0x0B),
            "usermems_present": _decode_bitmask(s, 0x09),
            "clips_present": _decode_bitmask(s, 0x0E),
        }

    def get_snapshot(self) -> dict[str, Any]:
        with self._lock:
            return self._build_snapshot_locked()

    def get_all_controls(self) -> list[dict[str, Any]]:
        with self._lock:
            out = []
            for cid in sorted(self._state):
                v = self._state[cid]
                f = u32_to_float(v)
                f_str = f"{f:.4f}" if (0x38000000 <= v <= 0x4F000000 and math.isfinite(f)) else ""
                out.append({
                    "sec": cid >> 16,
                    "ctrl": cid & 0xFFFF,
                    "cid": f"0x{cid:08x}",
                    "value": v,
                    "hex": f"0x{v:08x}",
                    "float": f_str,
                })
            return out

    def wait_for_update(self, last_version: int, timeout: float = 15.0) -> dict[str, Any] | None:
        with self._cond:
            if self._version == last_version:
                self._cond.wait(timeout=timeout)
            if self._version == last_version:
                return None
            return self._build_snapshot_locked()

    def send_pairs(self, pairs: list[tuple[int, int]]) -> None:
        with self._cond:
            if not self._connected:
                raise RuntimeError("SE-650 not connected")
            self._outbox.extend(pairs)
            for cid, val in pairs:
                self._state[cid] = val
            self._version += 1
            self._cond.notify_all()

    def set_batch(self, items: list[dict[str, Any]]) -> None:
        pairs: list[tuple[int, int]] = []
        for item in items:
            cid = int(str(item["cid"]), 0)
            is_float = bool(item.get("is_float", False))
            u32 = float_to_u32(float(item["value"])) if is_float else int(str(item["value"]), 0)
            pairs.append((cid, u32))
        if pairs:
            self.send_pairs(pairs)

    def set_pgm(self, inp: int) -> None:
        self.send_pairs([(0x00020056, int(inp))])

    def set_pvw(self, inp: int) -> None:
        self.send_pairs([(0x00020057, int(inp))])

    def set_trans_type(self, mode: int) -> None:
        self.send_pairs([(0x00020058, int(mode))])

    def set_wipe_pattern(self, pat: int) -> None:
        self.send_pairs([(0x00020000, int(pat))])

    def recall_user_mem(self, slot: int) -> None:
        self.send_pairs([(0x00080000, int(slot)), (0x00080003, 1)])

    def user_mem_action(self, slot: int, action: int) -> None:
        self.send_pairs([(0x00080000, int(slot) & 0xFFFFFFFF), (0x00080003, int(action))])

    def still_action(self, slot: int, action: int, buf_src: int | None = None) -> None:
        pairs: list[tuple[int, int]] = [(0x000A0000, int(slot))]
        if buf_src is not None:
            pairs.append((0x000A0001, int(buf_src)))
        pairs.append((0x000A0002, int(action)))
        self.send_pairs(pairs)

    def set_tbar(self, value: float) -> None:
        clamped = max(0.0, min(100.0, float(value)))
        self.send_pairs([(0x00020001, float_to_u32(clamped))])

    def trigger_auto(self) -> None:
        with self._lock:
            running = self._state.get(0x00070002, 0) == 2
        self.send_pairs([(0x00070000, 0 if running else 1)])

    def auto_mix_to(self, inp: int) -> dict[str, Any]:
        """Set PVW to inp, ensure MIX mode + TRANS BG, and trigger AUTO fade to PGM."""
        inp_i = int(inp)
        if not 0 <= inp_i <= 5:
            raise ValueError(f"input must be 0..5, got {inp_i}")
        with self._lock:
            cur_pgm = self._state.get(0x00020056, -1)
            cur_pvw = self._state.get(0x00020057, -1)
            cur_tt = self._state.get(0x00020058, 0)
            cur_bg = self._state.get(0x0002004F, 1)
            running = self._state.get(0x00070002, 0) == 2
        if running:
            return {"ok": True, "skipped": "running", "input": inp_i}
        if cur_pgm == inp_i:
            return {"ok": True, "skipped": "already_on_pgm", "input": inp_i}
        prep_pairs: list[tuple[int, int]] = []
        if cur_pvw != inp_i:
            prep_pairs.append((0x00020057, inp_i))
        if cur_tt != 0:
            prep_pairs.append((0x00020058, 0))
        if cur_bg == 0:
            prep_pairs.append((0x0002004F, 1))
        if prep_pairs:
            self.send_pairs(prep_pairs)
            time.sleep(0.06)
        self.send_pairs([(0x00070000, 1)])
        return {"ok": True, "input": inp_i, "prepped": bool(prep_pairs)}

    def trigger_cut(self) -> None:
        self.send_pairs([(0x00070000, 5)])

    def trigger_dsk_auto(self) -> None:
        pairs: list[tuple[int, int]] = []
        with self._lock:
            running = self._state.get(0x00070007, 0) == 2
            dsk1_pvw = self._state.get(0x00020052, 0)
            dsk2_pvw = self._state.get(0x00020053, 0)
        if running:
            pairs.append((0x00070005, 0))
        else:
            if not dsk1_pvw and not dsk2_pvw:
                pairs.append((0x00020052, 1))
            pairs.append((0x00070005, 1))
        self.send_pairs(pairs)

    def trigger_dsk_cut(self) -> None:
        self.send_pairs([(0x00070005, 5)])

    def trigger_ftb(self) -> None:
        with self._lock:
            running = self._state.get(0x0007000C, 0) == 2
        if running:
            self.send_pairs([(0x0007000A, 0)])
        else:
            self.send_pairs([(0x0002008C, 1), (0x0007000A, 1)])

    def set_procamp(
        self,
        inp: int,
        black: float | None = None,
        chroma: float | None = None,
        white: float | None = None,
        freeze: int | None = None,
        frame_mode: int | None = None,
        remap: int | None = None,
    ) -> None:
        base = 0x00030000 | ((int(inp) - 1) << 4)
        pairs: list[tuple[int, int]] = []
        if black is not None:
            pairs.append((base + 0, float_to_u32(float(black))))
        if chroma is not None:
            pairs.append((base + 1, float_to_u32(float(chroma))))
        if white is not None:
            pairs.append((base + 2, float_to_u32(float(white))))
        if freeze is not None:
            pairs.append((base + 5, int(freeze)))
        if frame_mode is not None:
            pairs.append((base + 6, int(frame_mode)))
        if remap is not None:
            pairs.append((base + 7, int(remap)))
        if pairs:
            self.send_pairs(pairs)

    def set_raw(self, cid: int, val: float | int, is_float: bool = False) -> None:
        u32 = float_to_u32(float(val)) if is_float else int(val)
        self.send_pairs([(cid, u32)])
