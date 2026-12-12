<div align="center">

<img src="web/static/logo-icon.png" width="116" alt="se650remote Logo" />

# 🎬 se650remote

### ⚡ Switcher Datavideo SE-650 Lewat LAN? *Remote Full Hardware + 1-Klik Fade Tanpa Ribet!*

[![Latest Release](https://img.shields.io/github/v/release/EmjiJaya/SE650-Remote?style=for-the-badge&color=2b76d6&label=Release)](https://github.com/EmjiJaya/SE650-Remote/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/EmjiJaya/SE650-Remote/total?style=for-the-badge&color=248e50&label=Downloads)](https://github.com/EmjiJaya/SE650-Remote/releases)
[![Platform](https://img.shields.io/badge/Windows-x64-0078D4?style=for-the-badge&logo=windows)](https://github.com/EmjiJaya/SE650-Remote/releases/latest)
[![Engine](https://img.shields.io/badge/Rust-DVIP%20LAN%20Engine-f58234?style=for-the-badge&logo=rust)](https://github.com/EmjiJaya/SE650-Remote/releases/latest)

<br />

[![Download se650remote Windows x64](https://img.shields.io/badge/⬇️_DOWNLOAD_WIN64-se650remote.exe-248e50?style=for-the-badge)](https://github.com/EmjiJaya/SE650-Remote/releases/latest)

👉 **[Klik di sini buat langsung download `se650remote.exe` versi terbaru!](https://github.com/EmjiJaya/SE650-Remote/releases/latest)**

</div>

---

## 📸 Intip Tampilannya — **Dark Glass Desktop** + **Full Hardware Control**!

Tampilan **frameless rounded dark glass** yang clean, tajam, lengkap dengan **PGM / PVW / 1-Klik MIX Bus**, layar **OLED BWC** tiap input, **live tally**, serta **badge shortcut QWERTY**!

<div align="center">

<img src="docs/preview.png" width="100%" alt="se650remote Desktop Preview" />

*Kontrol real-time Datavideo SE-650 (`10.10.10.92:5001 · FW 1.7.0.7`) langsung dari aplikasi desktop Windows native — sekaligus standby di jaringan LAN buat remote dari HP/tablet!*

</div>

---

## 🤔 Apa Sih **se650remote** Itu?

Software bawaan (*SwitcherImageImEx*) cuma bisa transfer Still & User Memory doang — padahal di balik port **Ethernet DVIP SE-650**, hampir semua kontrol hardware switcher sebenarnya bisa dikendalikan real-time!

**se650remote** adalah **Aplikasi Desktop Windows & LAN Remote Control** (*unofficial*) berbasis **Rust** yang ringan, single-file `.exe`, dan langsung ngobrol native dengan **Datavideo SE-650** lewat protokol **DVIP (`5009 / 5001 / 5002`)**. Bukan cuma ganti kamera PGM/PVW, kamu juga bisa **1-klik Auto Fade (`MIX`)**, rename nama input **live langsung ke Multiviewer OSD**, kelola **Still 10-bit `.pic`**, backup **User Memory `.mem`**, atur **ProcAmp BWC / Keyer / PiP / Audio**, sampai scan SE-650 di **Network Adapter tertentu**!

> **Catatan:** Project ini bersifat **unofficial** (independen & open-source), tidak berafiliasi dengan Datavideo Corporation.

---

## 🔥 Fitur Andalannya Apa Aja?

| ✨ Fitur | 🛠️ Penjelasan Singkat Biar Kebayang |
| :--- | :--- |
| 🪟 **Native Desktop App + LAN Server** | Single-file `se650remote.exe` (`~5 MB`) pakai Rust (`axum` + `tokio` + `tao`/`wry` WebView2), frameless dark-glass rounded window, sekaligus nyalain server LAN `0.0.0.0:5050` biar HP/tablet di Wi-Fi yang sama bisa ikut remote! |
| 🎛️ **PGM, PVW & 1-Klik MIX Bus** | Selain bus **PGM** (Cut langsung) dan **PVW**, ada baris **MIX** khusus: **1 klik** langsung mindahin PVW → paksa mode MIX + TRANS BG → jalanin **AUTO fade** mulus sesuai durasi **ME Rate**! |
| ⌨️ **QWERTY Live Switching** | Nggak sempat gerakin mouse pas acara live? Pakai **`Q–T`** buat **PVW**, **`A–G`** buat **PGM Cut**, dan **`Z–B`** buat **PGM Fade/MIX** (`Space` AUTO, `Enter` CUT)! |
| 🏷️ **Live OSD Input Rename (`cmd=10` + `18`)** | Ganti label `In 1–4` (`HDMI 1`, `Cam1`, dst.) **langsung muncul real-time di layar Multiviewer OSD**, tersimpan ke flash `input_names.mem`, dan otomatis sinkron ke tombol Web UI! |
| 🎨 **Inputs, ProcAmp BWC & Crosspoint** | Atur **Black Level**, **Chroma Gain**, **White Clip** per input (`S03`), **Freeze**, **Frame Mode**, serta **Crosspoint Remap** tanpa cabut-colok kabel HDMI/SDI. |
| 🟩 **Keyer 1/2, PiP, Logo, Wipe & Audio** | Kontrol lengkap Linear/Luma/Chroma Key, posisi/ukuran/crop/border **PiP**, **DSK/Logo** mask & fade, **FTB**, pola & border **Wipe**, output routing, serta **Audio Mixer** (`SDI1/SDI2/HDMI/Analog`). |
| 🖼️ **10-bit Still & Clip `.pic` Manager** | Preview thumbnail `.mini` (Still & Clip `#11+`), import PNG/JPG/WebP langsung ke 10-bit Rec.709 UYVY `.pic` (fit/cover/stretch + alpha), export `.png`/`.pic`, Grab/Load/Save/Delete, plus **10-bit Y/Cb/Cr Signal Analyzer**. |
| 💾 **User Memory `.mem` & Inspector** | Download/upload `dv001.mem..dv099.mem`, intip isi versi firmware & registernya sebelum di-load, recall/store **User Memory**, dan **Save System (`1000`)**. |
| 🌐 **Adapter-Specific UDP `5002` Scan** | Punya banyak adapter (Wi-Fi, VPN, ZeroTier, Ethernet)? Pilih adapter spesifik (mis. `Ethernet 10.10.10.53/24`), scan **UDP 5002**, lalu klik **Connect** untuk pindah target IP secara live! |

---

## ⌨️ Shortcut Keyboard (Live Switching Super Cepat)

| Tombol | Fungsi | Target Input |
| :--- | :--- | :--- |
| **`Q` `W` `E` `R` `T`** | Pilih **PVW** | `In 1`, `In 2`, `In 3`, `In 4`, `Still 1` |
| **`A` `S` `D` `F` `G`** | **PGM Cut** *(langsung)* | `In 1`, `In 2`, `In 3`, `In 4`, `Still 1` |
| **`Z` `X` `C` `V` `B`** | **PGM Fade / MIX** *(auto dissolve)* | `In 1`, `In 2`, `In 3`, `In 4`, `Still 1` |
| **`Space`** | Eksekusi **AUTO** | Active PVW → PGM |
| **`Enter`** | Eksekusi **CUT** | Active PVW → PGM |
| **`1`–`6` / `Shift+1`–`6`** | Shortcut klasik PVW / PGM | Termasuk `BKG` (`1`) sampai `Still 1` (`6`) |

*(Shortcut otomatis nonaktif saat mengetik di kolom input atau saat menekan `Ctrl` / `Alt` / `Meta`.)*

---

## 🗺️ Cara Kerja Koneksi DVIP LAN

```text
💻 se650remote.exe (Windows Desktop GUI + Axum LAN Server :5050)
   ├── 📱 Browser HP / Tablet di LAN ──► http://<IP-PC>:5050 (Live SSE Sync)
   └── 🔌 Port Ethernet Adapter PC (mis. 10.10.10.53)
          │
          ├──► TCP 5009 Allocator ──► 5001 (Real-Time 612 Control State)
          │                       └──► 5002 (Command Port: Still, Clip, .mem, OSD)
          └──► UDP 5002 Discovery (ETH_REQ Broadcast per Adapter)
                   │
                   ▼
         🎛️ Datavideo SE-650 Switcher (mis. 10.10.10.92)
```

---

## 🚀 Cara Pakai & Setup Pertama Kali (Anti Ribet!)

1. **Download `se650remote.exe`**  
   Ambil file **`se650remote.exe`** terbaru di halaman **[GitHub Releases](https://github.com/EmjiJaya/SE650-Remote/releases/latest)**.

2. **Hubungkan PC & SE-650 di Satu Jaringan LAN**  
   Sambungkan kabel LAN dari switcher Datavideo SE-650 ke PC/router kamu *(default IP SE-650 biasanya satu segmen, misal `10.10.10.92`)*.

3. **Jalankan `se650remote.exe`**  
   - Klik 2× **`se650remote.exe`** — jendela aplikasi langsung terbuka dan otomatis mencoba konek ke `10.10.10.92`.
   - *Catatan SmartScreen:* Kalau Windows munculin *"Windows protected your PC"*, klik **More info → Run anyway** ya (binary open-source ini belum memakai sertifikat kode berbayar).
   - **IP SE-650 berbeda?** Klik badge status di header atas *(atau buka tab **System & Raw**)* → pilih **Network Adapter** kabel LAN kamu → klik **Scan LAN (UDP 5002)** → klik tombol **Connect**!

4. **Opsi CLI Tambahan (Power User / Automation)**
   ```powershell
   # Scan otomatis SE-650 lewat UDP 5002 saat startup
   .\se650remote.exe --ip auto

   # Tentukan IP SE-650 & port web UI secara manual
   .\se650remote.exe --ip 10.10.10.92 --port 5050

   # Mode headless server saja (tanpa membuka jendela desktop GUI)
   .\se650remote.exe --ip 10.10.10.92 --host 0.0.0.0 --port 5050 --headless
   ```

---

## 🛠️ Build Dari Source (Rust & Python Fallback)

### 1. Build Native Windows `.exe` (Rust — Recommended)
Butuh **Rust (1.75+)** dan **Visual Studio Build Tools (MSVC)** di Windows (`Microsoft Edge WebView2 Runtime` sudah bawaan Windows 10/11):

```powershell
cd rust
cargo test
cargo build --release
# Hasil binary: rust\target\release\se650remote.exe
```

### 2. Jalankan Versi Python / Flask (Alternatif Cross-Platform)
```powershell
pip install -r web/requirements.txt
python web/app.py --ip 10.10.10.92 --port 5050
# Buka http://localhost:5050 di browser
```

---

## 📚 Dokumentasi Reverse Engineering DVIP

Hasil bedah lengkap protokol Ethernet Datavideo SE-650 (`5009` allocator, `S00..S14` register map, Command Port `cmd=0..21`, `.pic`/`.mini`, `dvXXX.mem`, `input_names.mem`, dan UDP `5002`) tersedia di folder [`docs/`](docs/):

- 📖 [`docs/SE650_REVERSE_ENGINEERING_DOCS.md`](docs/SE650_REVERSE_ENGINEERING_DOCS.md) — Dokumentasi teknis lengkap (12 bab)
- 📡 [`docs/SE650_PROTOCOL_SPEC.md`](docs/SE650_PROTOCOL_SPEC.md) — Spesifikasi paket & state machine DVIP
- 🗺️ [`docs/dvip_control_map.json`](docs/dvip_control_map.json) — Peta Control ID & Enum lengkap (JSON)

---

## 💻 Minimum Requirements

- 🖥️ **OS:** Windows 10 / Windows 11 (**64-bit / x64**)
- 🌐 **Runtime UI:** Microsoft Edge WebView2 Runtime *(sudah terpasang bawaan di Windows 10/11)*
- 🔌 **Jaringan:** Koneksi Ethernet LAN satu subnet dengan Datavideo SE-650 *(TCP `5001–5009` & UDP `5002`)*

---

<div align="center">

### 🏆 Official Release Channel

**Copyright:** [**Emji Jaya**](https://github.com/EmjiJaya/SE650-Remote) · **Developed by:** [**thonilux**](https://github.com/thonilux/)

📦 *[Browse All Releases & Downloads](https://github.com/EmjiJaya/SE650-Remote/releases)* · 📄 *[MIT License](LICENSE)*

© 2026 **Emji Jaya** · Developed by **thonilux**. All rights reserved.

</div>
