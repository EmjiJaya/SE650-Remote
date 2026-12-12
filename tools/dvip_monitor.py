"""Live DVIP Realtime Monitor / Sniffer for Datavideo SE-650."""

import argparse
import datetime
import json
import math
import socket
import struct
import time
from pathlib import Path


def recv_exact(sock: socket.socket, n: int) -> bytes:
    """Receive exactly n bytes or raise EOFError/timeout."""
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("Connection closed by SE-650")
        buf.extend(chunk)
    return bytes(buf)


def recv_packet(sock: socket.socket) -> tuple[int, list[tuple[int, int]]]:
    """Read one DVIP TCP packet: [uint32_le total_len, uint32_le flags, (cid, val)...]."""
    hdr = recv_exact(sock, 4)
    total_len = struct.unpack("<I", hdr)[0]
    if total_len < 8 or total_len > 1_048_576:
        raise ValueError(f"Invalid DVIP packet length: {total_len}")
    rest = recv_exact(sock, total_len - 4)
    flags = struct.unpack_from("<I", rest, 0)[0]
    pairs: list[tuple[int, int]] = []
    for off in range(4, len(rest) - 7, 8):
        cid, val = struct.unpack_from("<II", rest, off)
        pairs.append((cid, val))
    return flags, pairs


def allocate_rt_port(ip: str, alloc_port: int, timeout: float = 3.0) -> int:
    """Negotiate realtime port on TCP 5009."""
    with socket.create_connection((ip, alloc_port), timeout=timeout) as sock:
        sock.sendall(struct.pack("<II", 8, 0x55AA0001))
        resp = recv_exact(sock, 8)
    rlen, rval = struct.unpack("<II", resp)
    if rlen != 8 or (rval >> 16) != 0xAA55:
        raise RuntimeError(f"Unexpected allocator response: len={rlen}, val=0x{rval:08x}")
    return rval & 0xFFFF


def float_hint(val: int) -> str:
    """Return an IEEE-754 float32 hint if val looks like a plausible finite float."""
    if val == 0:
        return ""
    f = struct.unpack("<f", struct.pack("<I", val))[0]
    if math.isfinite(f) and 1e-4 <= abs(f) <= 1e5:
        return f" (float~{f:.4f})"
    return ""


def format_control_change(ts: str, cid: int, old_val: int | None, new_val: int) -> str:
    sec = cid >> 16
    ctrl = cid & 0xFFFF
    old_str = "None" if old_val is None else f"{old_val} (0x{old_val:08x})"
    extra = f" [Input {ctrl >> 4} sub=0x{ctrl & 0xF:x}]" if sec == 3 else ""
    return (
        f"[{ts}] S{sec:02d}:0x{ctrl:04x} (0x{cid:08x}){extra}: "
        f"{old_str} -> {new_val} (0x{new_val:08x}){float_hint(new_val)}"
    )


def save_snapshot(path: Path, ip: str, rt_port: int, state: dict[int, int]) -> None:
    sections: dict[str, dict[str, dict[str, object]]] = {}
    for cid in sorted(state):
        sec = cid >> 16
        ctrl = cid & 0xFFFF
        val = state[cid]
        sec_key = f"S{sec:02d}"
        ctrl_key = f"0x{ctrl:04x}"
        sections.setdefault(sec_key, {})[ctrl_key] = {
            "cid": f"0x{cid:08x}",
            "value": val,
            "hex": f"0x{val:08x}",
        }
    payload = {
        "ip": ip,
        "rt_port": rt_port,
        "cmd_port": rt_port + 1,
        "captured_at": datetime.datetime.now().isoformat(timespec="seconds"),
        "total_controls": len(state),
        "sections": sections,
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, indent=2), encoding="utf-8")


def run_monitor(args: argparse.Namespace) -> int:
    rt_port = allocate_rt_port(args.ip, args.alloc_port)
    print(f"Connected allocator {args.ip}:{args.alloc_port} -> rt_port={rt_port}, cmd_port={rt_port + 1}", flush=True)

    state: dict[int, int] = {}
    synced = False
    heartbeats = 0
    log_file = None
    if args.log:
        log_path = Path(args.log)
        log_path.parent.mkdir(parents=True, exist_ok=True)
        log_file = log_path.open("a", encoding="utf-8")

    start_time = time.monotonic()
    try:
        with socket.create_connection((args.ip, rt_port), timeout=5.0) as sock:
            sock.settimeout(5.0)
            while True:
                if args.duration > 0 and (time.monotonic() - start_time) >= args.duration:
                    break
                try:
                    flags, pairs = recv_packet(sock)
                except socket.timeout:
                    continue

                # Acknowledge / keepalive with 8-byte empty diff packet
                sock.sendall(struct.pack("<II", 8, 0))

                ts = datetime.datetime.now().strftime("%H:%M:%S.%f")[:-3]
                if not pairs:
                    if not synced and state:
                        synced = True
                        fw = state.get(0x00000003, 0)
                        fw_str = f"{(fw >> 24) & 0xFF}.{(fw >> 16) & 0xFF}.{(fw >> 8) & 0xFF}.{fw & 0xFF}"
                        sec_counts: dict[int, int] = {}
                        for cid in state:
                            sec_counts[cid >> 16] = sec_counts.get(cid >> 16, 0) + 1
                        print(
                            f"[{ts}] INITIAL SYNC COMPLETE: {len(state)} controls | FW={fw_str} | sections={sorted(sec_counts.items())}",
                            flush=True,
                        )
                        if args.snapshot:
                            save_snapshot(Path(args.snapshot), args.ip, rt_port, state)
                            print(f"[{ts}] Saved snapshot to {args.snapshot}", flush=True)
                        print("Monitoring live control changes (Ctrl+C to stop)...", flush=True)
                    heartbeats += 1
                    if args.show_heartbeats:
                        print(f"[{ts}] HEARTBEAT #{heartbeats} (flags=0x{flags:08x})", flush=True)
                    continue

                if not synced:
                    for cid, val in pairs:
                        state[cid] = val
                    continue

                for cid, val in pairs:
                    old_val = state.get(cid)
                    if old_val != val:
                        state[cid] = val
                        line = format_control_change(ts, cid, old_val, val)
                        print(line, flush=True)
                        if log_file is not None:
                            log_file.write(line + "\n")
                            log_file.flush()
    except KeyboardInterrupt:
        print("\nStopped by user.", flush=True)
    finally:
        if log_file is not None:
            log_file.close()

    print(f"Summary: controls={len(state)}, heartbeats={heartbeats}", flush=True)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Live DVIP Realtime Monitor for Datavideo SE-650")
    parser.add_argument("--ip", default="10.10.10.92", help="SE-650 IP address (default: 10.10.10.92)")
    parser.add_argument("--alloc-port", type=int, default=5009, help="DVIP allocator TCP port (default: 5009)")
    parser.add_argument("--snapshot", default="", help="Optional JSON path to save initial state")
    parser.add_argument(
        "--log",
        default=r"D:\son\se650\dvip_events.log",
        help="Path to append timestamped change events (default: D:\\son\\se650\\dvip_events.log)",
    )
    parser.add_argument("--duration", type=float, default=0.0, help="Seconds to run (0 = until Ctrl+C)")
    parser.add_argument("--show-heartbeats", action="store_true", help="Print empty 8-byte heartbeat packets")
    return run_monitor(parser.parse_args())


if __name__ == "__main__":
    raise SystemExit(main())
