# SE-650 Reverse Engineering & Project Checkpoint

> **Tanggal Checkpoint:** 2026-12-12  
> **Status Fase Reverse Engineering:** **100% SELESAI** (siap lanjut ke Fase 2 perbaikan mapping & fitur baru kapan saja user siap; Flask masih dimatikan).

---

## 1. Status Hardware & Server
- **Target Hardware:** Datavideo **SE-650** di LAN `10.10.10.92` (Firmware `1.7.0.7`, Main Ctrl `101`, Sys `7`).
- **Channel Ports (via Allocator `5009`):** `real_time_port = 5001`, `command_port = 5002` (saat ini Flask Web Remote di-**stop/terminate** atas permintaan user agar tidak bentrok dengan `SwitcherImageImEx_v0.9.7.6.exe` bawaan).
- **Catatan Akses REA MCP:** Gunakan REA + Ghidra **hanya** untuk PE x86 (`SwitcherImageImEx_v0.9.7.6.exe`). Binary ARM ELF (`merlin1_processor`, `merlin_streamer`) ditolak Windows Ghidra (`target_format_unsupported`), jadi analisis ELF ARM/DWARF/Python bytecode dilakukan lewat script Python read-only.

---

## 2. Peta File Penting di Workspace
- **Spesifikasi Protokol Utama:** [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md)
- **Peta Lengkap Control ID (346 entri tabel statis + 160 `S03` + 3 bitmask section, merged dgn live):** [dvip_control_map.json](file:///D:/son/se650/dvip_control_map.json)
- **Snapshot Live State Awal SE-650 (`612` kontrol):** [dvip_initial_state.json](file:///D:/son/se650/dvip_initial_state.json)
- **Target Reverse Engineering (PC Utility):** `D:\son\se650\SwitcherImageImEx_v0.9.7.6\v0.9.7.6\SwitcherImageImEx_v0.9.7.6.exe`
- **Target Reverse Engineering (Firmware SE-650/700):** `D:\son\se650\se650 se700 usb v1.7.0.7\Datavideo\software\se700mu\` (`merlin1_processor`, `merlin_streamer`, `t1-se650.pyc`, `merlin_init.sh`, `streamer_*.sh`)
- **Aplikasi Flask Web Remote (macOS Edition):**
  - Backend: [app.py](file:///D:/son/se650/web/app.py), [dvip_client.py](file:///D:/son/se650/web/dvip_client.py), [dvip_cmd.py](file:///D:/son/se650/web/dvip_cmd.py), [pic_codec.py](file:///D:/son/se650/web/pic_codec.py)
  - Frontend: [index.html](file:///D:/son/se650/web/templates/index.html) (backup lama: [index_legacy.html](file:///D:/son/se650/web/templates/index_legacy.html))

---

## 3. Hasil Reverse Engineering yang Sudah Tuntas (100% Verified)
1. **TCP Channel Allocator (`5009`) & RealTime DVIP (`rt_port`):** Framing 8-byte `(cid, val)` dengan keepalive ACK `8 byte`, sync awal `612` kontrol.
2. **Command Port (`rt_port + 1`):** Seluruh jump table `cmd = 0..21` (`0x0322c0`) terdekode lengkap — mencakup file I/O (`cmd=2..6,8,11..14,18`), streaming (`cmd=15`), upgrade (`cmd=16,17`), recorder (`cmd=19`), **`cmd=20` Chroma Keyer Auto**, dan **`cmd=21` Send OSD Menu Command**.
3. **Codec Biner `.pic` & `.mini`:** Header 20-byte `<5I`, interlaced 1080 (3 sampel 10-bit UYVY per `uint32_le`) / progressive 720p, matriks Rec.709 eksak, bit alfa tertanam pada chroma LSB, thumbnail `96×54` RGB32 (`20,736` bytes) — sudah terimplementasi di [pic_codec.py](file:///D:/son/se650/web/pic_codec.py).
4. **Full Control Table & Wrapper Mapping (`520` entri):** Emulasi static initializer `0x45b850..0x45c699` + traversal pohon konstruktor `0x40a680` + mapping `128` properti & `11` enum `machineControlObject` (`0x461c3c`) -> tersimpan rapi di [dvip_control_map.json](file:///D:/son/se650/dvip_control_map.json).
5. **State Machine Internal:**
   - **Keyer (`0x40ba50`), Transition (`0x40bc10`, `0x40bd80`, `0x40bdb0`), DSK (`0x40be10`), FTB (`0x40bfa0`):** DSK & FTB menggerakkan engine `S07:0x05..0x09` dan `S07:0x0a..0x0e` (Cut=`5`, Auto=`1`/`0` berdasarkan flag enable & running state `2`).
   - **Clip / Stinger Upload (`0x41ff20`):** Delete via `S13:0x0002=3`, upload tiap frame `.pic` via `cmd=2` dengan `slot_arg = (frame_idx << 16) | (1000 + clip_num)`, tidur `50 ms` per frame, lalu thumbnail `.mini` (`cmd=3`, `file_type=2`) & nama (`cmd=12`, `file_type=2`).
   - **UserMem SaveSystem & FactoryDefault (`0x425ce0`, `0x425be0`):** menulis `S08:0x0000 = 1000` (save system mem) atau `0xFFFFFFFF` (factory default) lalu trigger `S08:0x0003`.
   - **Per-Input ProcAmp (`0x40c820`):** `S03` untuk input `0..5` (`sub 0`=BlackLevel, `1`=ChromaGain, `2`=WhiteClip, `5`=FreezeMode, `6`=FrameMode, `7`=Remapping).
   - **Built-in Streamer (`merlin_streamer`):** `S12:0x0002` (`0..3`) + Command `0x0f`, pipeline GStreamer `mfw_v4lsrc ! vpuenc codec=12 (MJPEG) ! tcpserversink host=192.168.1.100 port=5000`.
6. **Bug Mapping di `web/` (Sudah Teridentifikasi, Belum Di-patch):** `7` ketidaksesuaian ID/enum pada [dvip_client.py](file:///D:/son/se650/web/dvip_client.py) dan [index.html](file:///D:/son/se650/web/templates/index.html) (`autoSave`, `busMatte` vs `wipeShade`, `HDMI1/SDI1`, `hdmiOut1080Mode`, `MV flags`, `audioSource` `0=External/1=Follow`, `HDMI1AudioEnable` `0x06` vs `SDI2` `0x05`). Lihat rinciannya di Section 8 [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md).
7. **Format Biner `dv%03d.mem` & `input_names.mem` (Live Verified):**
   - `dv%03d.mem`: `20B` header `<5I` (`format_ver=3`, `0x00650008`, `0x00010001`, `1`, `fw_ver`) + `N × 8B` pasangan `(uint32_le full_cid, uint32_le value)` (`606` pairs = `4,868 B` di FW `1.5.0.6`; `612` pairs = `4,916 B` di FW `1.7.0.7`).
   - `input_names.mem` (`cmd=18`): `576` bytes = `16 × 36B` fixed record (`4B` byte_len + `20B` UTF-16LE + `12B` trailer `08 00 65 00 01 00 01 00 01 00 00 00`). Lihat Section 9 [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md).
8. **`doChromaKeyerAuto` & `send_menu_command`:** `FUN_0042cc80` mengirim Command Port **`cmd = 20`** dengan argumen `keyer_idx` (`0` = Key 1 saat `delegateBus == 2`, else `1` = Key 2) lalu refresh state setelah `1800 ms`; `cmd = 21` mengirim OSD menu command ke `0x0442bc`. Lihat Section 5 [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md).
9. **Disassembly Lengkap `t1-se650.pyc` (`5002` UDP):** Hanya `CMD 0` (`ETH_REQ` -> 47B broadcast reply ke `UDP_DST_PORT`), `CMD 1` (`FWVER_REQ` -> 5B ACK), dan `CMD 6` (`E2P_DEFAULT` -> cek MAC + 5B ACK) yang diimplementasikan; `CMD 2..5` hanya konstanta stub. Lihat Section 2 [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md).
10. **Hardware Feature-Gating (`SE-650` vs `SE-700` vs `SE-1200`):** `merlin1_processor` mendeteksi model via `/home/se1200/config/version` (`major=1, minor=1` = SE-650) tetapi tetap menjalankan engine DVIP 15-section yang sama (`612` kontrol); batasan SE-650 ada pada FPGA `merlin_se650_ic.bit` (4 input, 1× SDI + 1× HDMI Out, `adau1361`), MCU panel `firmware_se650.bin`, pohon menu OSD, dan tabel nama default `0x07d400`. Lihat Section 9 [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md).

---

## 4. Sisa Pekerjaan Reverse Engineering
- **0 blocker tersisa — Fase Reverse Engineering 100% Selesai.**
- Opsional ke depan hanya verifikasi write live di fase coding (upload Clip penuh, tulis `input_names.mem`, `cmd=20` Auto Chroma, dan `cmd=21` OSD menu).

---

## 5. Antrean Fase Coding (Siap Dikerjakan Kapan Saja)
1. **Perbaiki 7 bug Control ID / Enum** di [dvip_client.py](file:///D:/son/se650/web/dvip_client.py) & [index.html](file:///D:/son/se650/web/templates/index.html) + perbaiki state machine `DSK` / `FTB` (`S07`).
2. **Tambah Fitur Baru:**
   - UI Kalibrasi / ProcAmp Individual per Input (`S03:0x00X0..X6`) + Lock/Preset + 10-bit Waveform/Vectorscope dari `.pic`.
   - Chroma Keyer Auto (`cmd=20`), OSD Menu Remote (`cmd=21`), & System Save (`S08:0x0000=1000`).
   - Clip / Stinger Manager (`S13`, `S14`, upload multi-frame `slot = (frame<<16)|(1000+clip)`).
   - Input Names Editor (`cmd=18`, `576B` 16×36B UTF-16LE) & `.mem` User Memory Inspector/Diff/Editor (`20B` hdr + `N×8B` pairs).
   - UDP Switcher Auto-Discovery (`5002`, listen di socket pengirim yang sama).

---

## 6. Prompt Lanjut Fase Coding (Copy-Paste)
> Mulai Fase 2 dari `D:\son\se650\REVERSE_CHECKPOINT.md`, `D:\son\se650\SE650_PROTOCOL_SPEC.md`, dan `D:\son\se650\dvip_control_map.json`: perbaiki dulu 7 bug Control ID/Enum di `web/dvip_client.py` dan `web/templates/index.html` serta state machine DSK/FTB (`S07`), lalu verifikasi dan lanjutkan fitur baru sesuai prioritas.
