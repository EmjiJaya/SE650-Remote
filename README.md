<div align="center">
  <img src="web/static/logo-mix.png" alt="se650remote" width="240" />
  <h1>se650remote</h1>
  <p><strong>Unofficial Native Windows Desktop &amp; LAN Web Remote Control for Datavideo SE-650</strong></p>
  <p>
    Built with Rust (<code>axum</code> + <code>tokio</code> + <code>tao</code> + <code>wry</code> WebView2) &bull; Direct DVIP Ethernet Protocol
  </p>
</div>

> **Disclaimer:** This is an **unofficial**, independent open-source remote control project for the Datavideo SE-650 digital video switcher and is not affiliated with or endorsed by Datavideo Corporation.

---

## Preview

<div align="center">
  <img src="docs/preview.png" alt="se650remote Desktop Preview" width="100%" />
</div>

---

## Key Features

- **Native Windows Desktop App (`se650remote.exe`) + Embedded LAN Web Server:**
  - Single self-contained Windows executable with frameless dark-glass rounded window (`DirectComposition` + WebView2) and built-in HTTP/SSE server (`0.0.0.0:5050`) so phones/tablets on the same LAN can control it simultaneously.
- **Full Switcher Bus & Direct 1-Click MIX Fade:**
  - Dedicated **PGM**, **PVW**, and **MIX (1-Click Auto-Fade)** bus rows (`BKG`, `In 1–4`, `Still`), OLED-style per-input BWC scribble strips, **CUT**, **AUTO**, **T-Bar**, **Mix / Wipe / Clip** mode, **Trans BG**, **Wipe Pattern / Softness / Border / Matte**, **Keyer PVW**, **PiP PVW**, **Logo On/Off**, and **User Memory** recall.
- **QWERTY Keyboard Switching:**
  - Fast live operation right from your keyboard (no clicking required).
- **Live Multiviewer OSD Input Naming (`cmd=10`) + Flash (`cmd=18`):**
  - Rename Inputs `1–4` live directly on the Multiviewer OSD and persist all 16 labels to `input_names.mem` (`cmd=18`).
- **Inputs & ProcAmp:**
  - Per-input **Black Level**, **Chroma Gain**, **White Clip** (`S03`), **Freeze**, **Frame Mode**, and **Crosspoint Remap**.
- **Keyer 1/2, Chroma Key, PiP & DSK/Logo:**
  - Full Linear / Luma / Chroma parameters, PiP position/scale/crop/border, Logo/DSK mask & fade, plus **FTB**.
- **10-bit Still & Clip Manager + `.pic` Signal Analyzer:**
  - Preview `.mini` thumbnails for Stills & Clips (`#11+`), import PNG/JPG/BMP/WebP/GIF or `.pic` directly into Still slots `1–999` (Rec.709 10-bit UYVY encoder with fit/cover/stretch & alpha), export `.png` / `.pic`, Grab/Load/Save/Delete, and run pure 10-bit Y/Cb/Cr waveform/histogram analysis.
- **User Memory `.mem` Backup & Inspector:**
  - Upload/download `dvXXX.mem`, inspect parsed firmware version & registers, store/recall UserMem `1–99`, and Save System (`slot 1000`).
- **Network Adapter-Specific UDP `5002` Discovery & 1-Click Live Connect:**
  - Enumerate local IPv4 adapters, broadcast `ETH_REQ` strictly on a chosen NIC (e.g., `Ethernet` vs `Wi-Fi`), and switch the connected SE-650 IP live without restarting.

---

## Keyboard Shortcuts

| Keys | Action | Targets |
|---|---|---|
| `Q` `W` `E` `R` `T` | Select **PVW** | `In 1`, `In 2`, `In 3`, `In 4`, `Still 1` |
| `A` `S` `D` `F` `G` | **PGM Cut** (immediate) | `In 1`, `In 2`, `In 3`, `In 4`, `Still 1` |
| `Z` `X` `C` `V` `B` | **PGM Fade / MIX** (auto dissolve) | `In 1`, `In 2`, `In 3`, `In 4`, `Still 1` |
| `Space` | Trigger **AUTO** transition | Active PVW → PGM |
| `Enter` | Trigger **CUT** transition | Active PVW → PGM |
| `1`–`6` / `Shift+1`–`6` | Legacy PVW / PGM select (includes `BKG`) | `BKG`, `In 1–4`, `Still 1` |

*(Shortcuts automatically pause while typing in text inputs or holding `Ctrl`/`Alt`/`Meta`.)*

---

## Quick Start (Windows `.exe`)

Download **`se650remote.exe`** from [GitHub Releases](https://github.com/EmjiJaya/SE650-Remote/releases) or build it from source:

- **Double-click `se650remote.exe`** — opens the native desktop window and connects to `10.10.10.92:5009` by default.
- **CLI options:**
  ```powershell
  # Auto-discover SE-650 on LAN (UDP 5002) at startup
  .\se650remote.exe --ip auto

  # Specify SE-650 IP and HTTP port
  .\se650remote.exe --ip 10.10.10.92 --port 5050

  # Run headless HTTP/SSE server only (no desktop GUI window)
  .\se650remote.exe --ip 10.10.10.92 --host 0.0.0.0 --port 5050 --headless
  ```

---

## Build from Source

### 1. Rust Native Windows Binary (Recommended)
Requires **Rust (1.75+)** and **Visual Studio Build Tools (MSVC)** on Windows (`Microsoft Edge WebView2 Runtime` is pre-installed on Windows 10/11).

```powershell
cd rust
cargo test
cargo build --release
# Output: rust\target\release\se650remote.exe
```

### 2. Python / Flask Server (Cross-Platform Fallback)
```powershell
pip install -r web/requirements.txt
python web/app.py --ip 10.10.10.92 --port 5050
# Open http://localhost:5050
```

---

## Project Structure

```text
SE650-Remote/
├── rust/                  # Native Rust backend + tao/wry WebView2 desktop shell
│   ├── src/
│   │   ├── main.rs        # Axum HTTP/SSE server + frameless Windows GUI
│   │   ├── dvip_client.rs # Persistent DVIP TCP real-time client & state machine
│   │   ├── dvip_cmd.rs    # Command Port client, .mem parser, NIC UDP 5002 discovery
│   │   └── pic_codec.rs   # 10-bit Rec.709 .pic/.mini codec & calibration analyzer
│   ├── assets/            # Windows multi-size .ico
│   ├── build.rs           # Windows resource & icon embedding
│   └── Cargo.toml
├── web/                   # Shared UI & Python/Flask fallback backend
│   ├── templates/index.html
│   ├── static/            # Brand logos & favicon (PNG)
│   ├── app.py
│   ├── dvip_client.py
│   ├── dvip_cmd.py
│   ├── pic_codec.py
│   └── requirements.txt
├── tools/                 # Standalone CLI DVIP diagnostic utilities
│   ├── dvip_ctl.py
│   └── dvip_monitor.py
├── docs/                  # Complete SE-650 DVIP reverse-engineering reference
│   ├── SE650_REVERSE_ENGINEERING_DOCS.md
│   ├── SE650_PROTOCOL_SPEC.md
│   ├── REVERSE_CHECKPOINT.md
│   └── dvip_control_map.json
├── LICENSE                # MIT License
└── README.md
```

---

## Protocol Documentation

Complete reverse-engineering documentation of the Datavideo SE-650 DVIP Ethernet protocol (`5009` allocator, `S00..S14` real-time sections, `cmd=0..21` command port, `.pic`/`.mini`, `dvXXX.mem`, `input_names.mem`, and UDP `5002` discovery) is available in [`docs/`](docs/):

- [`docs/SE650_REVERSE_ENGINEERING_DOCS.md`](docs/SE650_REVERSE_ENGINEERING_DOCS.md) — Complete 12-chapter technical manual
- [`docs/SE650_PROTOCOL_SPEC.md`](docs/SE650_PROTOCOL_SPEC.md) — Protocol & packet specification
- [`docs/dvip_control_map.json`](docs/dvip_control_map.json) — Machine-readable control ID & enum map

---

## Credits & License

- **Copyright:** **Emji Jaya** — https://github.com/EmjiJaya/SE650-Remote
- **Developed by:** **thonilux** — https://github.com/thonilux/
- **License:** [MIT](LICENSE)
