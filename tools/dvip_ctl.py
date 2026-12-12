"""Live DVIP Remote Control CLI for Datavideo SE-650."""

import argparse
import math
import socket
import struct
import time


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("Connection closed by SE-650")
        buf.extend(chunk)
    return bytes(buf)


def recv_packet(sock: socket.socket) -> tuple[int, list[tuple[int, int]]]:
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
    with socket.create_connection((ip, alloc_port), timeout=timeout) as sock:
        sock.sendall(struct.pack("<II", 8, 0x55AA0001))
        resp = recv_exact(sock, 8)
    rlen, rval = struct.unpack("<II", resp)
    if rlen != 8 or (rval >> 16) != 0xAA55:
        raise RuntimeError(f"Unexpected allocator response: len={rlen}, val=0x{rval:08x}")
    return rval & 0xFFFF


def float_to_u32(val: float) -> int:
    return struct.unpack("<I", struct.pack("<f", val))[0]


def u32_to_float(val: int) -> float:
    return struct.unpack("<f", struct.pack("<I", val))[0]


def float_hint(val: int) -> str:
    if val == 0:
        return ""
    f = u32_to_float(val)
    if math.isfinite(f) and 1e-4 <= abs(f) <= 1e5:
        return f" (float~{f:.2f})"
    return ""


def connect_and_sync(ip: str, alloc_port: int) -> tuple[socket.socket, dict[int, int]]:
    rt_port = allocate_rt_port(ip, alloc_port)
    sock = socket.create_connection((ip, rt_port), timeout=5.0)
    sock.settimeout(5.0)
    state: dict[int, int] = {}
    while True:
        _, pairs = recv_packet(sock)
        sock.sendall(struct.pack("<II", 8, 0))
        if not pairs:
            if state:
                break
            continue
        for cid, val in pairs:
            state[cid] = val
    return sock, state


def send_and_observe(
    sock: socket.socket,
    state: dict[int, int],
    pairs: list[tuple[int, int]],
    observe_sec: float = 0.8,
) -> list[tuple[int, int | None, int]]:
    # Wait for next packet (heartbeat), then reply with our write payload
    _, rx_pairs = recv_packet(sock)
    for cid, val in rx_pairs:
        state[cid] = val

    total_len = 8 + 8 * len(pairs)
    pkt = bytearray(struct.pack("<II", total_len, 0))
    for cid, val in pairs:
        pkt.extend(struct.pack("<II", cid, val))
    sock.sendall(bytes(pkt))

    changes: list[tuple[int, int | None, int]] = []
    deadline = time.monotonic() + observe_sec
    while time.monotonic() < deadline:
        try:
            _, rx = recv_packet(sock)
        except socket.timeout:
            break
        sock.sendall(struct.pack("<II", 8, 0))
        for cid, val in rx:
            old = state.get(cid)
            if old != val:
                state[cid] = val
                changes.append((cid, old, val))
                sec = cid >> 16
                ctrl = cid & 0xFFFF
                print(
                    f"  RX S{sec:02d}:0x{ctrl:04x} (0x{cid:08x}): {old} -> {val}{float_hint(val)}",
                    flush=True,
                )
    return changes


def print_status(state: dict[int, int]) -> None:
    trans_names = {0: "Mix", 1: "Wipe", 2: "Clip"}
    pgm = state.get(0x00020056)
    pvw = state.get(0x00020057)
    ttype = state.get(0x00020058)
    tbar = u32_to_float(state.get(0x00020001, 0))
    me_rate = state.get(0x00070003)
    dsk_rate = state.get(0x00070008)
    ftb_rate = state.get(0x0007000D)

    print(
        f"PGM={pgm} | PVW={pvw} | Trans={trans_names.get(ttype, ttype)} | T-Bar={tbar:.2f} "
        f"| Rates(M/E={me_rate}, DSK={dsk_rate}, FTB={ftb_rate})"
    )
    tally_map = {0: "Off", 1: "PVW", 4: "PGM", 5: "PGM+PVW", 6: "Trans"}
    tallies = [
        f"In{i+1}={tally_map.get(state.get(0x0000000A + i, 0), state.get(0x0000000A + i))}"
        for i in range(5)
    ]
    print("Tally: " + " | ".join(tallies))
    print("Proc Amp (Input 1..4):")
    for i in range(4):
        base = 0x00030000 | (i << 4)
        blk = u32_to_float(state.get(base + 0, 0))
        chr_ = u32_to_float(state.get(base + 1, 0))
        wht = u32_to_float(state.get(base + 2, 0))
        remap = state.get(base + 7)
        print(f"  In{i+1} (remap={remap}): Black={blk:.2f}, Chroma={chr_:.2f}, White={wht:.2f}")


def main() -> int:
    parser = argparse.ArgumentParser(description="Live DVIP Remote Control for Datavideo SE-650")
    parser.add_argument("--ip", default="10.10.10.92", help="SE-650 IP (default: 10.10.10.92)")
    parser.add_argument("--alloc-port", type=int, default=5009, help="Allocator port (default: 5009)")
    sub = parser.add_subparsers(dest="cmd", required=True)

    sub.add_parser("status", help="Read current switcher status, tally, and Proc Amp")

    p_pgm = sub.add_parser("pgm", help="Set PGM bus input (1..5)")
    p_pgm.add_argument("input", type=int, choices=range(1, 6))

    p_pvw = sub.add_parser("pvw", help="Set PVW bus input (1..5)")
    p_pvw.add_argument("input", type=int, choices=range(1, 6))

    p_tt = sub.add_parser("trans-type", help="Set transition type")
    p_tt.add_argument("mode", choices=["mix", "wipe", "clip"])

    p_tb = sub.add_parser("tbar", help="Set T-Bar position (0.0..100.0)")
    p_tb.add_argument("value", type=float)

    sub.add_parser("auto", help="Trigger M/E AUTO transition")
    sub.add_parser("dsk-auto", help="Trigger DSK AUTO transition")
    sub.add_parser("ftb", help="Trigger FTB (Fade to Black)")

    p_pa = sub.add_parser("procamp", help="Set per-input Proc Amp (Black, Chroma, White)")
    p_pa.add_argument("input", type=int, choices=range(1, 5))
    p_pa.add_argument("--black", type=float, default=None)
    p_pa.add_argument("--chroma", type=float, default=None)
    p_pa.add_argument("--white", type=float, default=None)

    p_raw = sub.add_parser("raw", help="Send raw (cid, value) pair")
    p_raw.add_argument("cid", help="Control ID in hex, e.g. 0x00020057")
    p_raw.add_argument("value", help="Value (int, or float when --float is passed)")
    p_raw.add_argument("--float", dest="is_float", action="store_true")
    p_raw.add_argument("--observe", type=float, default=0.8)

    args = parser.parse_args()
    sock, state = connect_and_sync(args.ip, args.alloc_port)
    try:
        if args.cmd == "status":
            print_status(state)
            return 0

        pairs: list[tuple[int, int]] = []
        observe_sec = 0.8

        if args.cmd == "pgm":
            pairs = [(0x00020056, args.input)]
        elif args.cmd == "pvw":
            pairs = [(0x00020057, args.input)]
        elif args.cmd == "trans-type":
            mode_map = {"mix": 0, "wipe": 1, "clip": 2}
            pairs = [(0x00020058, mode_map[args.mode])]
        elif args.cmd == "tbar":
            pairs = [(0x00020001, float_to_u32(args.value))]
        elif args.cmd == "auto":
            pairs = [(0x00070000, 1)]
            observe_sec = 2.0
        elif args.cmd == "dsk-auto":
            pairs = [(0x00070005, 1)]
            observe_sec = 1.5
        elif args.cmd == "ftb":
            pairs = [(0x0007000A, 1)]
            observe_sec = 2.0
        elif args.cmd == "procamp":
            base = 0x00030000 | ((args.input - 1) << 4)
            if args.black is not None:
                pairs.append((base + 0, float_to_u32(args.black)))
            if args.chroma is not None:
                pairs.append((base + 1, float_to_u32(args.chroma)))
            if args.white is not None:
                pairs.append((base + 2, float_to_u32(args.white)))
            if not pairs:
                raise SystemExit("Pass at least one of --black, --chroma, or --white")
        elif args.cmd == "raw":
            cid = int(args.cid, 0)
            val = float_to_u32(float(args.value)) if args.is_float else int(args.value, 0)
            pairs = [(cid, val)]
            observe_sec = args.observe

        tx_desc = ", ".join(f"0x{c:08x}={v}{float_hint(v)}" for c, v in pairs)
        print(f"TX -> {tx_desc}", flush=True)
        send_and_observe(sock, state, pairs, observe_sec=observe_sec)
    finally:
        sock.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
