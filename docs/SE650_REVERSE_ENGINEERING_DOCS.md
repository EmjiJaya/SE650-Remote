# Dokumentasi Lengkap Reverse Engineering — Datavideo SE-650

> **Versi Dokumen:** 1.0 (Complete Reverse Engineering Baseline)  
> **Tanggal:** 2026-12-12  
> **Target Hardware Uji:** Datavideo SE-650 @ `10.10.10.92` (Firmware `1.7.0.7` / `0x01070007`, Total Kontrol Live: `612`)  
> **Artefak Terkait:** [SE650_PROTOCOL_SPEC.md](file:///D:/son/se650/SE650_PROTOCOL_SPEC.md) · [dvip_control_map.json](file:///D:/son/se650/dvip_control_map.json) · [dvip_initial_state.json](file:///D:/son/se650/dvip_initial_state.json) · [REVERSE_CHECKPOINT.md](file:///D:/son/se650/REVERSE_CHECKPOINT.md)

---

## Daftar Isi
1. [Bab 1: Ringkasan Eksekutif & Inventaris Artefak Biner](#bab-1-ringkasan-eksekutif--inventaris-artefak-biner)
2. [Bab 2: Metodologi & Peta Alamat Biner Utama](#bab-2-metodologi--peta-alamat-biner-utama)
3. [Bab 3: Arsitektur Sistem & Alur Komunikasi](#bab-3-arsitektur-sistem--alur-komunikasi)
4. [Bab 4: Protokol UDP Discovery (`t1-se650.pyc`, Port `5002`)](#bab-4-protokol-udp-discovery-t1-se650pyc-port-5002)
5. [Bab 5: TCP Channel Allocator (`5009`) & RealTime DVIP Protocol (`rt_port`)](#bab-5-tcp-channel-allocator-5009--realtime-dvip-protocol-rt_port)
6. [Bab 6: Katalog Lengkap 11 Enum Resmi (`machineControlObject`, `0x461c3c`)](#bab-6-katalog-lengkap-11-enum-resmi-machinecontrolobject-0x461c3c)
7. [Bab 7: Referensi Lengkap Control ID DVIP (Seluruh 15 Section `S00`–`S14`)](#bab-7-referensi-lengkap-control-id-dvip-seluruh-15-section-s00s14)
8. [Bab 8: State Machine Kontrol Panel & Command Senders](#bab-8-state-machine-kontrol-panel--command-senders)
9. [Bab 9: Protokol Command Port (`rt_port + 1`, Lengkap `cmd = 0..21`)](#bab-9-protokol-command-port-rt_port--1-lengkap-cmd--021)
10. [Bab 10: Spesifikasi Format File Biner Switcher](#bab-10-spesifikasi-format-file-biner-switcher)
11. [Bab 11: Arsitektur Firmware (`merlin1_processor`, `merlin_streamer`) & Feature-Gating SE-650](#bab-11-arsitektur-firmware-merlin1_processor-merlin_streamer--feature-gating-se-650)
12. [Bab 12: Audit Kode Web Remote Saat Ini & Roadmap Fase 2](#bab-12-audit-kode-web-remote-saat-ini--roadmap-fase-2)

---

## Bab 1: Ringkasan Eksekutif & Inventaris Artefak Biner

Reverse engineering ini dilakukan untuk membedah 100% protokol komunikasi, peta register kontrol **DVIP**, format file biner internal (`.pic`, `.mini`, `dv%03d.mem`, `input_names.mem`), serta arsitektur firmware **Datavideo SE-650**. Tujuannya adalah membangun ulang utilitas resmi `SwitcherImageImEx` agar tidak sekadar mentransfer gambar still/clip, melainkan mampu mengendalikan seluruh fungsi hardware switcher (panel kontrol, menu OSD internal, kalibrasi ProcAmp per-input, keyer, matte, multiview, audio, dan otomasi memori) melalui aplikasi Web Remote modern.

### Ringkasan Hasil Utama
- **Protokol Jaringan Terbuka Sepenuhnya:** UDP Discovery (`5002`), TCP Channel Allocator (`5009`), RealTime DVIP State Sync (`rt_port`), Command Port `22` handler `cmd = 0..21` (`rt_port + 1`), dan Streaming MJPEG `merlin_streamer` (`5000`).
- **346 Entri Tabel Statis & 520 Field Wrapper Terpetakan:** Seluruh tabel `offsetof()` yang diinisialisasi saat runtime (`0x45b850..0x45c699`) berhasil direkonstruksi beserta `128` properti dan `11` enum `machineControlObject`, diverifikasi silang dengan `612` kontrol live dari hardware SE-650.
- **Codec & Memori Biner 100% Lossless:** Format `.pic` 10-bit UYVY (interlaced 1080 & progressive 720p, matriks Rec.709, alfa tertanam), thumbnail `.mini` `96×54` RGB32, file memori `dv%03d.mem` (`20B` header + `N×8B` pairs), dan `input_names.mem` (`576B` = `16×36B` UTF-16LE).
- **Audit Hardware vs Software:** Ditemukan akar masalah fitur DSK Auto/FTB serta **7 bug Control ID/Enum** pada kode Web Remote fase awal.

### Inventaris Artefak yang Dianalisis

#### 1. Utilitas PC Resmi
| Nama File | Format | Ukuran (Bytes) | SHA-256 (16 hex) | Peran |
| :--- | :--- | ---: | :--- | :--- |
| [SwitcherImageImEx_v0.9.7.6.exe](file:///D:/son/se650/SwitcherImageImEx_v0.9.7.6/v0.9.7.6/SwitcherImageImEx_v0.9.7.6.exe) | PE x86 (Qt5/QML MinGW) | 1,758,720 | `8ebbddaef1ec64ca` | Klien PC resmi berisi class `DVIP`, `machineControlObject`, `panel_file_system_driver`, codec `.pic`/`.mini` |

#### 2. Paket Firmware Switcher (`se700mu/` v1.7.0.7)
| Nama File | Ukuran (Bytes) | SHA-256 (16 hex) | Deskripsi |
| :--- | ---: | :--- | :--- |
| `file_list.txt` | 1,462 | `e2e88bf9c88d08aa` | Modul/aset sistem firmware `se700mu` |
| `firmware_hs1200.bin` | 131,328 | `55d25d6bf88b0e88` | Firmware MCU panel HS-1200 |
| `firmware_se650.bin` | 131,328 | `cb8503c8ed26ccca` | Firmware MCU panel kontrol fisik **SE-650** |
| `firmware_se700.bin` | 131,328 | `b6763606efead3f9` | Firmware MCU panel SE-700 |
| `font16.fnt` | 8,488,248 | `f6d2349909594bbd` | Bitmap font OSD switcher (8.48 MB) |
| `install.sh` | 1,300 | `4b2243c3bea89948` | Script installer update USB firmware |
| `ipu_bg_overlay_sdc.ko` | 10,860 | `d800e247dfb70c02` | Modul/aset sistem firmware `se700mu` |
| `ipu_csi_enc.ko` | 9,013 | `9426a51fe8abf9a2` | Modul/aset sistem firmware `se700mu` |
| `ipu_fg_overlay_sdc.ko` | 12,971 | `d9965213fc0450e1` | Modul/aset sistem firmware `se700mu` |
| `ipu_still.ko` | 7,766 | `4fe0e944ec294884` | Modul/aset sistem firmware `se700mu` |
| `ipu_video.ko` | 10,942 | `cf6e43ccfada3628` | Modul/aset sistem firmware `se700mu` |
| `language.txt` | 67,426 | `8859969c1cffb22a` | Tabel lokalisasi string menu OSD |
| `language.txt.bak` | 65,708 | `633b84f4cc80d14e` | Modul/aset sistem firmware `se700mu` |
| `merlin1_processor` | 452,123 | `75f486f2727d2833` | Daemon utama ARM 32-bit ELF (DVIP, Command Port 0..21, Menu OSD, Driver FPGA) |
| `merlin_driver.ko` | 17,798 | `9a706f3a0d53498f` | Modul kernel driver utama FPGA Merlin |
| `merlin_init.sh` | 2,253 | `d4bc8912fe2b94a2` | Script inisialisasi boot switcher (load bitstream FPGA, modul kernel, daemon) |
| `merlin_se1200_ic.bit` | 2,183,403 | `b0ba7b9c6ac29c16` | Bitstream FPGA SE-1200 / HS-1200 / HS-1300 |
| `merlin_se650_ic.bit` | 2,192,023 | `7ce3a85f24ad2685` | Bitstream FPGA khusus hardware **SE-650** |
| `merlin_se700_ic.bit` | 2,189,615 | `b9bd7fb930bc0fb8` | Bitstream FPGA SE-700 |
| `merlin_streamer` | 59,785 | `bcf1e55dcbe9eb5c` | Daemon GStreamer MJPEG streaming ARM ELF (dengan DWARF `.debug_macinfo`) |
| `merlin_v4l2_capture.ko` | 38,512 | `3adb4a4c84db5e21` | Modul kernel Video4Linux2 capture untuk streamer |
| `mxc_mipi_csi2.ko` | 14,720 | `068577204b6fa990` | Modul/aset sistem firmware `se700mu` |
| `output_ctrl.sh` | 108 | `cb1fab5158a737ce` | Helper kontrol output display Linux |
| `streamer_full.sh` | 101 | `be1094e34cddb2af` | Pipeline `gst-launch` MJPEG full resolution (`host=192.168.1.100 port=5000`) |
| `streamer_resize.sh` | 238 | `982405a6f3ec7e53` | Pipeline `gst-launch` MJPEG resized (`1/2`, `1/4`, `1/6`) |
| `t1-hs1200.pyc` | 6,905 | `72ac6f6090087bd9` | Varian UDP Discovery untuk HS-1200 |
| `t1-hs1300.pyc` | 6,905 | `e524c9c9f1ff8ec6` | Varian UDP Discovery untuk HS-1300 |
| `t1-se650.pyc` | 6,905 | `a340d4d8f88e3487` | Service UDP Discovery Port `5002` Python 2.6 (`ipfinder_svr V0.5`, `SE-650__`) |
| `t1.pyc` | 6,905 | `c81b823b5f7d8a30` | Varian UDP Discovery untuk SE-1200 |
| `uImage` | 3,827,432 | `f571a2639b7169da` | Kernel Linux embedded ARM i.MX6 |

---

## Bab 2: Metodologi & Peta Alamat Biner Utama

### Teknik Analisis yang Digunakan
1. **Decompilasi & Analisis PE x86 (`SwitcherImageImEx_v0.9.7.6.exe` via REA/Ghidra):**
   - Karena GCC MinGW menginisialisasi tabel pasangan `(ctrl_id, offsetof(...))` di segmen `.data` (`0x461020..0x461ba8`) pada saat startup melalui `0x45b850..0x45c699`, dilakukan **emulasi instruksi x86** pada fungsi tersebut untuk mengekstrak seluruh `343` tulisan `offsetof()` secara presisi.
   - Dilakukan **traversal AST/pseudocode** terhadap konstruktor root `FUN_0040a680` dan seluruh `30+` konstruktor turunannya, menghasilkan `520` entri pemetaan `wrapper_offset <-> raw_offset <-> (type, min, max)` tanpa satu pun fungsi yang terlewat.
   - Metadata Qt5 (`machineControlObject` @ `0x461c3c`, `panel_file_system_driver` @ `0x461c54`, `DVIP` @ `0x461ccc`) dibaca langsung dari struktur `QMetaObject` + tabel string `QByteArrayData` (`242` method, `128` properti, `11` enum).
2. **Analisis ELF ARM 32-bit (`merlin1_processor` & `merlin_streamer` via Python):**
   - Inspeksi langsung seksi ELF (`.text` @ `0x9f70`, `.rodata` @ `0x64f88`, `.data` @ `0x7a330`), tabel jump `switch` ARM untuk `22` Command Port handlers (`0x0322c0..0x032314`), RTTI C++ (`CDV_*_Ctrl`, `CMenu_*`), serta `.debug_macinfo` pada `merlin_streamer`.
3. **Dekoder Bytecode Python 2.6 (`t1-se650.pyc`, magic `6df20d0a`):**
   - Ditulis parser `marshal` + disassembler opcode Python 2.6 untuk membaca logika lengkap `ipfinder_svr V0.5`.
4. **Verifikasi Hardware Live Read-Only (`10.10.10.92`):**
   - Snapshot RealTime (`dvip_initial_state.json`, `612` kontrol), fetch `.mini` & `.pic` Still #1 (`5,529,620` B), `dv001.mem`/`dv002.mem`/`dv999.mem`, dan `input_names.mem` (`cmd=18`).

### Peta Alamat Kunci (`SwitcherImageImEx_v0.9.7.6.exe`)
| Virtual Address | Simbol / Peran | Keterangan |
| :--- | :--- | :--- |
| `0x00404ca0`, `0x00405280`, `0x004064a0` | Channel Allocator & Dual Socket | Handshake TCP `5009` (`0x55AA0001`), buka `rt_port` dan `cmd_port = rt_port + 1` |
| `0x00404380`, `0x00404290`, `0x00404970` | RealTime DVIP RX/TX | Parsing paket `(length >> 3)` dan pengiriman perubahan kontrol |
| `0x00405c00`, `0x00405c60`, `0x00429d30` | Command Port Packet Builder | Framing request command port & pengiriman ke `cmd_port` |
| `0x00408410`, `0x004086b0`, `0x00408a20` | 15-Section DVIP Lookup Engine | Lookup `section_id (0..14) -> ctrl_id -> raw struct offset` (`DAT_005a98b0`) |
| `0x0045b850..0x0045c699` | Static `offsetof()` Initializer | Mengisi `343` offset struct ke tabel `.data` (`0x461020..0x461ba8`) |
| `0x0040a680` | Root State Wrapper Constructor | Membangun hirarki `520` objek properti (`FUN_0040a640` uint, `FUN_004328d0` float) |
| `0x0040ba50`, `0x0040bc10`, `0x0040bd80`, `0x0040bdb0` | Keyer & M/E Transition Senders | Logika state machine Keyer, Mix/Wipe, Cut (`=5`), dan Auto (`=1`/`0`) |
| `0x0040be10`, `0x0040bfa0`, `0x0040c050`, `0x0040c7a0` | DSK, FTB, Delegate, T-Bar | Pengendali `S07:0x05..0x0e` untuk DSK Auto/Cut, FTB, dan T-Bar float |
| `0x0040c820` | `getInputWrapper(idx)` | Pemetaan `Input 0..5` ke offset `0x1224 + idx * 0x90` (`S03`) |
| `0x0041ff20`, `0x00420f70` | `doClipsTransport`, `doImportClips` | Delete `S13:0x0002=3`, upload `.pic` per frame `slot=(frame<<16)\|(1000+clip)` |
| `0x00425be0`, `0x00425ce0` | `loadFactoryDefault`, `saveSystemMem` | `S08:0x0000 = 0xFFFFFFFF` / `1000` + trigger `S08:0x0003` |
| `0x004262b0`, `0x00427cb0` | `exportMemory`, `importMemory` | Simpan & muat `dv%03d.mem`, `dv%03d.name`, dan `input_names.mem` |
| `0x0042cc80`, `0x00417f60` | `doChromaKeyerAuto` | Mengirim Command Port `cmd=20` (`keyer_idx`), refresh setelah `1800 ms` |
| `0x00436090`, `0x00437550`, `0x00437aa0`, `0x00437b10`, `0x00437d00` | Codec `.pic` 10-bit | Packer/unpacker 10-bit UYVY 3-in-1 `uint32_le`, Rec.709 matrix, Alpha LSB |
| `0x00439490` | UDP Discovery Scan (`ETH_REQ`) | Kirim 11B `ETH_REQ` ke UDP `5002` & parsing balasan `47` byte |
| `0x0043f200`, `0x00461c3c` | `machineControlObject` | `242` method, `128` Q_PROPERTY, `11` Q_ENUMS |
| `0x00461c54` | `panel_file_system_driver` | `20` Command Port methods |

### Peta Alamat Kunci (`merlin1_processor`, ARM ELF)
| Virtual Address | Peran | Keterangan |
| :--- | :--- | :--- |
| `0x000322b4..0x00032314` | Jump Table Command Port (`0..21`) | `CMP r3, #21` lalu `LDRLS pc, [pc, r3, lsl #2]` untuk `22` handler |
| `0x00032168` (`cmd=20`) | `chroma_keyer_auto_setup` | Menjalankan auto sampling Chroma Keyer pada FPGA |
| `0x000321e8` (`cmd=21`) | `send_menu_command` | Mengirim kode perintah menu OSD ke dispatcher `0x000442bc` |
| `0x00037298`, `0x00037a10` | `dvproc_driver::initialise` | Memuat bitstream FPGA `merlin_se650_ic.bit` / `se700` / `se1200` |
| `0x00044940..0x000449fc` | Pemilihan Tabel Nama Input | Memilih tabel `0x07d054` (SE-1200), `0x07d234` (SE-700), atau `0x07d400` (SE-650) |
| `0x00063a68..0x00063d90` | Startup Model Detection | Membaca `/home/se1200/config/version` (`major.minor`) untuk identifikasi model |

---

## Bab 3: Arsitektur Sistem & Alur Komunikasi

### Diagram Arsitektur Komponen
```mermaid
flowchart LR
  Client["PC / Flask Web Remote"] -->|"UDP 5002 (ETH_REQ)"| PyFinder["t1-se650.pyc (ipfinder_svr V0.5)"]
  Client -->|"TCP 5009 (Handshake 0x55AA0001)"| Proc["merlin1_processor (ARM Daemon)"]
  Client <-->|"TCP rt_port (DVIP 15 Section)"| Proc
  Client <-->|"TCP rt_port+1 (Command 0..21)"| Proc
  Client -.->|"TCP 5000 (MJPEG Stream)"| Streamer["merlin_streamer (GStreamer vpuenc)"]
  Proc -->|"merlin_driver.ko"| FPGA["FPGA (merlin_se650_ic.bit)"]
  Proc <-->|"Serial / SPI"| MCU["Panel MCU (firmware_se650.bin)"]
  Proc -->|"I2C / I2S"| Audio["Audio Codec (ADAU1361)"]
  Proc <-->|"V4L2 Capture"| Streamer
```

### Diagram Urutan Koneksi & Sinkronisasi
```mermaid
sequenceDiagram
  participant C as Client (PC / Flask)
  participant U as t1-se650.pyc (UDP 5002)
  participant P as merlin1_processor (TCP)
  C->>U: Broadcast UDP 5002: 00 0b 80 00 ETH_REQ
  U-->>C: Broadcast Reply 47B ke UDP_DST_PORT (IP, MAC, Netmask, GW)
  C->>P: TCP Connect Port 5009
  C->>P: TX 8B: [len=8][0x55AA0001]
  P-->>C: RX 8B: [len=8][(0xAA55<<16) | rt_port]
  Note over C,P: Tutup port 5009, buka RealTime (rt_port) & Command (rt_port+1)
  C->>P: TCP Connect rt_port
  P-->>C: Initial Sync Paket #1 (499 pasang) + Paket #2 (113 pasang) = 612 kontrol
  C->>P: Keepalive ACK 8B: [8, 0]
  C->>P: TX DVIP Set: [len, 0, full_cid, val, ...]
  C->>P: TCP Connect rt_port+1 (Command Port)
  C->>P: TX Command: [len, cmd_id, ...args]
  P-->>C: RX Reply: [len, status/ok, ...data]
```

---

## Bab 4: Protokol UDP Discovery (`t1-se650.pyc`, Port `5002`)

File `t1-se650.pyc` (`6,905` bytes, magic Python 2.6 `6df20d0a`) menjalankan layanan discovery bernama `ipfinder_svr V0.5` dengan `HOSTNAME = "SE-650__"` pada interface `eth0`.

### Cara Kerja Socket & Pitfall Penting (`dvipRtn`)
- Listener membuka socket UDP dan bind `("", 5002)` lalu memanggil `recvfrom(1024)`.
- Port sumber pengirim disimpan sebagai `UDP_DST_PORT = remote_ip[1]`, lalu `sock_rcv.close()`.
- Balasan dikirim lewat fungsi `dvipRtn(rtnData)` yang membuat socket baru, bind `(localIP, 5002)` dengan `SO_BROADCAST`, lalu mengirim ke **`("<broadcast>", UDP_DST_PORT)`** (`255.255.255.255`).
- **Implikasi Implementasi Client:** Karena balasan dikirim sebagai UDP broadcast ke **port sumber socket pengirim (`UDP_DST_PORT`)**, client harus melakukan `recvfrom()` pada **socket pengirim yang sama** (di subnet yang sama) dan jangan langsung menutupnya atau mengharapkan balasan unicast jika subnet berbeda.

### Tabel Konstanta & Command Dispatch `t1-se650.pyc`
| Cmd ID | Nama Konstanta | Payload String (`struct`) | Status di `t1-se650.pyc` | Keterangan |
| :---: | :--- | :--- | :--- | :--- |
| `0` | `BROADCAST_CMD_00` | `7s` (`"ETH_REQ"`) | **Aktif** | Format request `>H2B7s` `(11, 128, 0, b"ETH_REQ")`. Membalas `ETH_REQ_rtn` (`47` bytes). |
| `1` | `BROADCAST_CMD_01` | `9s` (`"FWVER_REQ"`) | **Aktif (Stub ACK)** | Membalas `>H3B` `(5, 128, 1, 6=ACK)`. |
| `2` | `BROADCAST_CMD_02` | `12s` (`"SET_DHCPMODE"`) | Konstanta Saja | Tidak didispatch; config DHCP dilakukan via DVIP `S01:0x0006`. |
| `3` | `BROADCAST_CMD_03` | `9s` (`"SET_IPADR"`) | Konstanta Saja | Tidak didispatch; config IP dilakukan via DVIP `S01:0x0007..0x0009`. |
| `4` | `BROADCAST_CMD_04` | `5s` (`"RESET"`) | Konstanta Saja | Tidak didispatch. |
| `5` | `BROADCAST_CMD_05` | `10s` (`"BOOTLOADER"`) | Konstanta Saja | Tidak didispatch. |
| `6` | `BROADCAST_CMD_06` | `11s` (`"E2P_DEFAULT"`) | **Aktif (Stub ACK)** | Format request `>H2B6B11s` `(21, 128, 6, mac[6], b"E2P_DEFAULT")`. Cek cocok `mac[6]`, balas `(5, 128, 6, 6=ACK)`. |

### Struktur Paket Balasan `ETH_REQ_rtn` (47 Bytes / `0x2f`, Big-Endian)
- **Format `struct.pack`:** `>h2BB15sB6B4B4B4B4B4B`
| Offset | Tipe | Ukuran | Nilai / Makna |
| :--- | :--- | :---: | :--- |
| `0..2` | `int16` (`h`) | 2 | Panjang total paket (`47`) |
| `2..3` | `uint8` (`B`) | 1 | `BROADCAST_TYPECODE` (`128` / `0x80`) |
| `3..4` | `uint8` (`B`) | 1 | Command ID (`0`) |
| `4..5` | `uint8` (`B`) | 1 | `DHCP` flag (`1` jika `IPADDR0` & `DHCP` aktif di `/etc/rc.d/rc.conf`, selain itu `0`) |
| `5..20` | `char[15]` (`15s`) | 15 | `HOSTNAME_IP`: `"SE-650__" + str(last_ip_octet)` di-pad nol (`\x00`) |
| `20..21` | `uint8` (`B`) | 1 | Reserved (`0`) |
| `21..27` | `uint8[6]` (`6B`) | 6 | MAC Address interface `eth0` |
| `27..31` | `uint8[4]` (`4B`) | 4 | IP Address `eth0` |
| `31..35` | `uint8[4]` (`4B`) | 4 | Subnet Mask `eth0` |
| `35..39` | `uint8[4]` (`4B`) | 4 | Default Gateway (dibaca dari `/proc/net/route`) |
| `39..43` | `uint8[4]` (`4B`) | 4 | DNS Primary hardcoded: `8.8.8.8` |
| `43..47` | `uint8[4]` (`4B`) | 4 | DNS Secondary hardcoded: `168.95.1.1` |

---

## Bab 5: TCP Channel Allocator (`5009`) & RealTime DVIP Protocol (`rt_port`)

### 1. Handshake TCP Port `5009` (`0x1391`)
- Klien membuka koneksi TCP ke port `5009` lalu mengirim 8 byte little-endian:
  ```text
  Request : 08 00 00 00 01 00 AA 55   (uint32_le length=8, uint32_le magic=0x55AA0001)
  Response: 08 00 00 00 [lo][hi] AA 55 (uint32_le length=8, uint32_le payload)
  ```
- Validasi `(payload >> 16) == 0xAA55`. Port kanal yang dialokasikan adalah:
  - `real_time_port = payload & 0xFFFF` (wajib `>= 5000`; live `10.10.10.92` mengalokasikan `5001`, `5003`, dst.)
  - `command_port = real_time_port + 1` (`5002`, `5004`, dst.)

### 2. Framing RealTime DVIP (`rt_port`)
```text
+--------------------+--------------------+---------------------------------------+
| uint32_le length   | uint32_le flags/0  | Array N x 8 bytes:                    |
| (total termasuk 4B)|                    | [uint32_le full_cid][uint32_le value] |
+--------------------+--------------------+---------------------------------------+
```
- `full_control_id = (section_id << 16) | control_id` (Little-Endian `uint32`).
- **Initial Sync:** Setelah koneksi `rt_port` dibuka, switcher langsung mengirim seluruh snapshot state saat ini (`612` kontrol dalam 2 paket: `499` + `113` pasangan).
- **Keepalive ACK:** Untuk setiap paket yang diterima dari switcher, klien mengirim balik paket kosong `8` byte: `08 00 00 00 00 00 00 00`.
- **Representasi Nilai:** Bertipe `uint32_le` untuk enum/boolean/integer, atau **IEEE-754 `float32` little-endian** yang dikemas sebagai 4 byte `uint32` (contoh `100.0` = `0x42c80000`, `1.0` = `0x3f800000`).

### 3. Ringkasan 15 Section DVIP (`FUN_00408410`)
| Section | Nama | Jumlah Kontrol Statis / Ekspansi | Jumlah Live (`10.10.10.92`) | Fungsi Utama |
| :--- | :--- | :---: | :---: | :--- |
| `S00` | `SystemStatus` | 41 | 41 | Status sistem, versi SW/FPGA, Tally input, lampu panel, free space |
| `S01` | `SystemConfig` | 21 | 22 | Standar video HD (`HdStandard`), network IP/DHCP, `autoSave` |
| `S02` | `Switcher` | 190 | 194 | PGM/PVW Bus, TransType, Wipe/Shade, Key1/Key2, DSK1/DSK2, Chroma, Mask, BKG Matte, PiP 1/2 |
| `S03` | `Input` | 160 | 160 | Kontrol per-input (16 slot x 10 sub-ctrl): BlackLevel, ChromaGain, WhiteClip, Freeze, Frame, Remap |
| `S04` | `Crosspoint` | 3 | 16 | Crosspoint bus mapping & master enable `bEnableRemapping` |
| `S05` | `Output` | 25 | 22 | Multiview layout/flags, HDMI/SDI1/SDI2 routing, GPI Out, Tally mode |
| `S06` | `Audio` | 8 | 10 | Audio source, mode (Off/Digital/Analog), analog level, embedded enable (SDI1/SDI2/HDMI1) |
| `S07` | `Transition` | 15 | 15 | 3 Transition Engines (M/E `0..4`, DSK `5..9`, FTB `10..14`) |
| `S08` | `UserMem` | 17 | 17 | User Memory & Save System (`1000`) / Factory Default (`0xFFFFFFFF`) |
| `S09` | `UserMemMask` | 32 | 32 | Bitmask 32x `uint32` slot User Memory yang terisi (slot `1..999`) |
| `S10` | `Still` | 6 | 6 | Still control (select slot, buffer source, Load/Save/Grab/Delete) |
| `S11` | `StillMask` | 32 | 32 | Bitmask 32x `uint32` slot Still yang terisi |
| `S12` | `Stream` | 3 | 3 | Kontrol streaming `merlin_streamer` (`streamSize`: Full/Half/Quarter/Sixth) |
| `S13` | `Clip` | 7 | 10 | Clip control (`clipSelect`, action, packed `curclipFrame` / `totalclipFrames`) |
| `S14` | `ClipMask` | 32 | 32 | Bitmask 32x `uint32` slot Clip yang terisi |

---

## Bab 6: Katalog Lengkap 11 Enum Resmi (`machineControlObject`, `0x461c3c`)

Seluruh konstanta enum diekstrak langsung dari struktur Qt5 `QMetaObject` milik `machineControlObject`:

### `Dv_src_select_Enum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DV_SRC_BLACK` |
| `1` | `DV_SRC_INPUT_01` |
| `2` | `DV_SRC_INPUT_02` |
| `3` | `DV_SRC_INPUT_03` |
| `4` | `DV_SRC_INPUT_04` |
| `5` | `DV_SRC_INPUT_05` |
| `6` | `DV_SRC_INPUT_06` |
| `7` | `DV_SRC_INPUT_07` |
| `8` | `DV_SRC_INPUT_08` |
| `9` | `DV_SRC_INPUT_09` |
| `10` | `DV_SRC_INPUT_10` |
| `11` | `DV_SRC_INPUT_11` |
| `12` | `DV_SRC_INPUT_12` |
| `13` | `DV_SRC_INPUT_13` |
| `14` | `DV_SRC_INPUT_14` |
| `15` | `DV_SRC_INPUT_15` |
| `16` | `DV_SRC_INPUT_16` |
| `17` | `DV_SRC_MATTE` |
| `18` | `DV_SRC_PATTERN` |
| `19` | `DV_SRC_PINP` |
| `20` | `DV_SRC_STILL1` |
| `21` | `DV_SRC_PGM` |
| `22` | `DV_SRC_PVW` |
| `23` | `DV_SRC_PGM_DSK1` |
| `24` | `DV_SRC_PVW_DSK1` |
| `25` | `DV_SRC_PGM_CLEAN` |
| `26` | `DV_SRC_PVW_CLEAN` |
| `27` | `DV_SRC_MULTIVIEW` |
| `28` | `DV_SRC_MAX` |

### `KeyControlEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `KEYER_CONTROL_ON` |
| `1` | `KEYER_CONTROL_LIN` |
| `2` | `KEYER_CONTROL_LUMA` |
| `3` | `KEYER_CONTROL_CHROMA` |
| `4` | `KEYER_CONTROL_MATTE` |
| `5` | `KEYER_CONTROL_TOP` |
| `6` | `KEYER_CONTROL_SELF` |
| `7` | `KEYER_CONTROL_SPLIT` |
| `8` | `KEYER_CONTROL_PINP` |
| `9` | `KEYER_CONTROL_PINP_LITE` |

### `TransitionControlEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `TRANSITION_CONTROL_BACKGROUND` |
| `1` | `TRANSITION_CONTROL_KEY_0_PGM` |
| `2` | `TRANSITION_CONTROL_KEY_1_PGM` |
| `3` | `TRANSITION_CONTROL_KEY_0_PVW` |
| `4` | `TRANSITION_CONTROL_KEY_1_PVW` |
| `5` | `TRANSITION_CONTROL_PRIORITY` |
| `6` | `TRANSITION_CONTROL_TRANS_PVW` |
| `7` | `TRANSITION_CONTROL_REVERSE` |
| `8` | `TRANSITION_CONTROL_NORMAL_REVERSE` |
| `9` | `TRANSITION_CONTROL_MIX` |
| `10` | `TRANSITION_CONTROL_WIPE` |
| `11` | `TRANSITION_CONTROL_CLIP` |

### `DskTransitionEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DSK_TRANSITION_DSK_0_PGM` |
| `1` | `DSK_TRANSITION_DSK_1_PGM` |
| `2` | `DSK_TRANSITION_DSK_0_PVW` |
| `3` | `DSK_TRANSITION_DSK_1_PVW` |
| `4` | `DSK_TRANSITION_CUT` |
| `5` | `DSK_TRANSITION_AUTO_TRANS` |

### `FTBEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `FTB_ENABLE` |
| `1` | `FTB_FTB` |

### `Se1200DelegateBus`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DSK_0_BUS_DELEGATE` |
| `1` | `DSK_1_BUS_DELEGATE` |
| `2` | `KEY_0_BUS_DELEGATE` |
| `3` | `KEY_1_BUS_DELEGATE` |

### `LAMPSTATE`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `LAMP_OFF_STATE` |
| `1` | `LAMP_GREEN_ON_STATE` |
| `2` | `LAMP_ORANGE_ON_STATE` |
| `3` | `LAMP_RED_STATE` |

### `StandardHDEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DVSTD_HD1080I_60` |
| `1` | `DVSTD_HD1080I_59_94` |
| `2` | `DVSTD_HD1080I_50` |
| `3` | `DVSTD_HD720P_60` |
| `4` | `DVSTD_HD720P_59_94` |
| `5` | `DVSTD_HD720P_50` |

### `DV_AudioModeEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DV_AUDIO_MODE_OFF` |
| `1` | `DV_AUDIO_MODE_DIGITAL` |
| `2` | `DV_AUDIO_MODE_ANALOG` |

### `DV_Audio_SourceEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DV_AUDIO_SOURCE_EXTERNAL` |
| `1` | `DV_AUDIO_SOURCE_FOLLOW` |
| `2` | `DV_AUDIO_SOURCE_INPUT1` |
| `3` | `DV_AUDIO_SOURCE_INPUT2` |
| `4` | `DV_AUDIO_SOURCE_INPUT3` |
| `5` | `DV_AUDIO_SOURCE_INPUT4` |
| `6` | `DV_AUDIO_SOURCE_INPUT5` |
| `7` | `DV_AUDIO_SOURCE_INPUT6` |
| `8` | `DV_AUDIO_SOURCE_INPUT7` |
| `9` | `DV_AUDIO_SOURCE_INPUT8` |

### `DV_Audio_Analog_LevelEnum`
| Nilai | Konstanta Resmi |
| :---: | :--- |
| `0` | `DV_AUDIO_ANALOG_LEVEL_AUTO` |
| `1` | `DV_AUDIO_ANALOG_LEVEL_SMPTE` |
| `2` | `DV_AUDIO_ANALOG_LEVEL_EBU` |

---

## Bab 7: Referensi Lengkap Control ID DVIP (Seluruh 15 Section `S00`–`S14`)

> Tabel berikut dirender otomatis dari [dvip_control_map.json](file:///D:/son/se650/dvip_control_map.json) + hasil verifikasi live dari SE-650 (`10.10.10.92`, FW `1.7.0.7`).

### Section `S00` — `SystemStatus`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00000000` | `0x000c` | `uint` | - | Video Standard aktif (`StandardHDEnum`) | `2` (`0x00000002`) |
| `0x0001` | `0x00000001` | `0x0010` | `uint` | `0..9999999` | Board / hardware ID (`8`) | `8` (`0x00000008`) |
| `0x0002` | `0x00000002` | `0x0014` | `uint` | `0..9999999` | `MERLIN_CTRL_MAIN_VERSION` (`101`) | `101` (`0x00000065`) |
| `0x0003` | `0x00000003` | `0x0018` | `uint` | `0..9999999` | Software Version packed (`0x01070007` = FW `1.7.0.7`) | `17235975` (`0x01070007`) |
| `0x0004` | `0x00000004` | `0x001c` | `uint` | `0..9999999` | - | `2686453527` (`0xa0200717`) |
| `0x0005` | `0x00000005` | `0x0020` | `uint` | `0..9999999` | - | `256` (`0x00000100`) |
| `0x0006` | `0x00000006` | `0x0024` | `uint` | `0..9999999` | - | `2` (`0x00000002`) |
| `0x0007` | `0x00000007` | `0x0028` | `uint` | `0..9999999` | - | `1` (`0x00000001`) |
| `0x0008` | `0x00000008` | `0x0000` | `uint` | `0..20` | - | `1` (`0x00000001`) |
| `0x0009` | `0x00000009` | `0x0004` | `uint` | - | `MERLIN_CTRL_SYSTEM_VERSION` (`7`) | `7` (`0x00000007`) |
| `0x000a` | `0x0000000a` | `0x0038` | `uint` | `0..3` | Tally Input 1 (`0`=Off, `1`=PVW, `4`=PGM, `5`=PGM+PVW) | `0` (`0x00000000`) |
| `0x000b` | `0x0000000b` | `0x003c` | `uint` | `0..3` | Tally Input 2 | `0` (`0x00000000`) |
| `0x000c` | `0x0000000c` | `0x0040` | `uint` | `0..3` | Tally Input 3 | `0` (`0x00000000`) |
| `0x000d` | `0x0000000d` | `0x0044` | `uint` | `0..3` | Tally Input 4 | `5` (`0x00000005`) |
| `0x000e` | `0x0000000e` | `0x0048` | `uint` | `0..3` | Tally Input 5 / Still | `0` (`0x00000000`) |
| `0x000f` | `0x0000000f` | `0x004c` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0010` | `0x00000010` | `0x0050` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0011` | `0x00000011` | `0x0054` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0012` | `0x00000012` | `0x0058` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0013` | `0x00000013` | `0x005c` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0014` | `0x00000014` | `0x0060` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0015` | `0x00000015` | `0x0064` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0016` | `0x00000016` | `0x0068` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0017` | `0x00000017` | `0x006c` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0018` | `0x00000018` | `0x0070` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0019` | `0x00000019` | `0x0074` | `uint` | - | - | `0` (`0x00000000`) |
| `0x001a` | `0x0000001a` | `0x0078` | `uint` | - | - | `0` (`0x00000000`) |
| `0x001b` | `0x0000001b` | `0x007c` | `uint` | - | - | `0` (`0x00000000`) |
| `0x001c` | `0x0000001c` | `0x0080` | `uint` | - | - | `0` (`0x00000000`) |
| `0x001d` | `0x0000001d` | `0x0084` | `uint` | - | - | `0` (`0x00000000`) |
| `0x001e` | `0x0000001e` | `0x0088` | `uint` | `0..3` | - | `3` (`0x00000003`) |
| `0x001f` | `0x0000001f` | `0x008c` | `uint` | `0..3` | Transition Active State (`1`=Idle, `2`=Transitioning) | `1` (`0x00000001`) |
| `0x0020` | `0x00000020` | `0x0090` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0021` | `0x00000021` | `0x0094` | `uint` | `0..3` | Keyer 1 Lamp Feedback (`0`=Off, `3`=Red/On) | `0` (`0x00000000`) |
| `0x0022` | `0x00000022` | `0x0098` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0023` | `0x00000023` | `0x009c` | `uint` | `0..3` | Keyer 2 / PiP Lamp Feedback (`0`=Off, `3`=Red/On) | `0` (`0x00000000`) |
| `0x0024` | `0x00000024` | `0x00a0` | `uint` | `0..3` | DSK 1 (Logo) PGM Lamp Feedback | `0` (`0x00000000`) |
| `0x0025` | `0x00000025` | `0x00a4` | `uint` | `0..3` | DSK 1 PVW / Secondary Lamp Feedback | `0` (`0x00000000`) |
| `0x0026` | `0x00000026` | `0x00a8` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0027` | `0x00000027` | `0x00ac` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0028` | `0x00000028` | `0x0034` | `uint` | `0..9999999` | `freeSpaceInfo`, `importClipState` | `665` (`0x00000299`) |

### Section `S01` — `SystemConfig`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00010000` | `0x00b0` | `uint` | `0..10` | `HdStandard` | `2` (`0x00000002`) |
| `0x0001` | `0x00010001` | `0x00b4` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0002` | `0x00010002` | `0x00b8` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0003` | `0x00010003` | `0x00bc` | `uint` | `0..8` | - | `0` (`0x00000000`) |
| `0x0004` | `0x00010004` | `0x00c0` | `uint` | `0..9999` | - | `0` (`0x00000000`) |
| `0x0005` | `0x00010005` | `0x00c4` | `uint` | `0..9999` | - | `0` (`0x00000000`) |
| `0x0006` | `0x00010006` | `0x00c8` | `uint` | `0..1` | `isConnectHost`, `useStaticIP` | `0` (`0x00000000`) |
| `0x0007` | `0x00010007` | `0x00cc` | `uint` | `0..4294967295` | `ipAddr` | `168430172` (`0x0a0a0a5c`) |
| `0x0008` | `0x00010008` | `0x00d0` | `uint` | `0..4294967295` | `netMask` | `4294967040` (`0xffffff00`) |
| `0x0009` | `0x00010009` | `0x00d4` | `uint` | `0..4294967295` | `gateway` | `3232235777` (`0xc0a80101`) |
| `0x000a` | `0x0001000a` | `0x00d8` | `uint` | - | - | `906498310` (`0x36081106`) |
| `0x000b` | `0x0001000b` | `0x00dc` | `uint` | - | - | `7` (`0x00000007`) |
| `0x000c` | `0x0001000c` | `0x00e0` | `uint` | - | - | `0` (`0x00000000`) |
| `0x000d` | `0x0001000d` | `0x00e4` | `uint` | - | - | `0` (`0x00000000`) |
| `0x000e` | `0x0001000e` | `0x00e8` | `uint` | - | - | `0` (`0x00000000`) |
| `0x000f` | `0x0001000f` | `0x00ec` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0010` | `0x00010010` | `0x00f0` | `uint` | - | - | `1` (`0x00000001`) |
| `0x0011` | `0x00010011` | `0x00f4` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0012` | `0x00010012` | `0x00f8` | `uint` | `0..1` | `autoSave` | `1` (`0x00000001`) |
| `0x0013` | `0x00010013` | `0x00fc` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0014` | `0x00010014` | `0x0100` | `uint` | - | - | `1` (`0x00000001`) |

> **Tambahan Live FW `1.7.0.7` pada `S01` (tidak ada di tabel statis `0.9.7.6`):** `0x0015` (`val=0` / `0x00000000`)

### Section `S02` — `Switcher`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00020000` | `0x0108` | `uint` | `1..99` | `wipePatternNum` | `1` (`0x00000001`) |
| `0x0001` | `0x00020001` | `0x010c` | `float` | `0..100` | `wipeLevel` | `0` (`0x00000000`) |
| `0x0002` | `0x00020002` | `0x0110` | `float` | `-16..16` | `wipePositionX` | `0` (`0x00000000`) |
| `0x0003` | `0x00020003` | `0x0114` | `float` | `-16..16` | `wipePositionY` | `0` (`0x00000000`) |
| `0x0004` | `0x00020004` | `0x0118` | `float` | `-16..16` | - | `0` (`0x00000000`) |
| `0x0005` | `0x00020005` | `0x011c` | `float` | `0..100` | `wipeSoft` | `0` (`0x00000000`) |
| `0x0006` | `0x00020006` | `0x0120` | `float` | `-100..100` | - | `0` (`0x00000000`) |
| `0x0007` | `0x00020007` | `0x0124` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0008` | `0x00020008` | `0x0128` | `float` | `0..100` | `wipeBorderWidth` | `1` (`0x3f800000`) |
| `0x0009` | `0x00020009` | `0x012c` | `uint` | `0..1` | `wipeBorderEnable` | `1` (`0x00000001`) |
| `0x000a` | `0x0002000a` | `0x0130` | `float` | `0..360` | `wipeBorderHue` | `0` (`0x00000000`) |
| `0x000b` | `0x0002000b` | `0x0138` | `float` | `0..100` | `wipeBorderSat` | `80` (`0x42a00000`) |
| `0x000c` | `0x0002000c` | `0x0134` | `float` | `0..100` | `wipeBorderLuma` | `100` (`0x42c80000`) |
| `0x000d` | `0x0002000d` | `0x013c` | `uint` | `0..20` | `wipeBorderSource` | `0` (`0x00000000`) |
| `0x000e` | `0x0002000e` | `0x0140` | `float` | `0..360` | `wipeShadeHue` | `0` (`0x00000000`) |
| `0x000f` | `0x0002000f` | `0x0148` | `float` | `0..100` | `wipeShadeSat` | `80` (`0x42a00000`) |
| `0x0010` | `0x00020010` | `0x0144` | `float` | `0..100` | `wipeShadeLuma` | `100` (`0x42c80000`) |
| `0x0011` | `0x00020011` | `0x014c` | `float` | `0..100` | `wipeShadeSoft` | `0` (`0x00000000`) |
| `0x0012` | `0x00020012` | `0x0150` | `float` | `-100..100` | `wipeShadePos` | `0` (`0x00000000`) |
| `0x0013` | `0x00020013` | `0x0154` | `uint` | `0..1` | `Key1.keyerControlLift`, `Key1.keyerControlGain`, `Key1.keyerControlOpacity`, `Key1.keyerControlInvert`, `Key1.linearOpacity` | `0` (`0x00000000`) |
| `0x0014` | `0x00020014` | `0x0158` | `uint` | `0..22` | - | `1` (`0x00000001`) |
| `0x0015` | `0x00020015` | `0x015c` | `uint` | `0..22` | - | `0` (`0x00000000`) |
| `0x0016` | `0x00020016` | `0x0160` | `float` | `0..100` | - | `100` (`0x42c80000`) |
| `0x0017` | `0x00020017` | `0x0164` | `float` | `-100..100` | - | `0` (`0x00000000`) |
| `0x0018` | `0x00020018` | `0x0168` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x0019` | `0x00020019` | `0x016c` | `uint` | `0..2` | - | `2` (`0x00000002`) |
| `0x001a` | `0x0002001a` | `0x0170` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x001b` | `0x0002001b` | `0x0174` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x001c` | `0x0002001c` | `0x0178` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x001d` | `0x0002001d` | `0x017c` | `float` | `0..360` | `Key1.keyerMatteHue` | `0` (`0x00000000`) |
| `0x001e` | `0x0002001e` | `0x0184` | `float` | `0..100` | `Key1.keyerMatteSat` | `80` (`0x42a00000`) |
| `0x001f` | `0x0002001f` | `0x0180` | `float` | `0..100` | `Key1.keyerMatteLuma` | `100` (`0x42c80000`) |
| `0x0020` | `0x00020020` | `0x0188` | `uint` | `0..1` | - | `1` (`0x00000001`) |
| `0x0021` | `0x00020021` | `0x018c` | `float` | `0..360` | `Key1.chromaBgnMatteHue` | `110` (`0x42dc0000`) |
| `0x0022` | `0x00020022` | `0x0194` | `float` | `0..100` | - | `80` (`0x42a00000`) |
| `0x0023` | `0x00020023` | `0x0190` | `float` | `0..100` | `Key1.chromaBgnMatteLuma` | `80` (`0x42a00000`) |
| `0x0024` | `0x00020024` | `0x0198` | `float` | `0..360` | `Key1.chromaKeyAcc` | `160` (`0x43200000`) |
| `0x0025` | `0x00020025` | `0x019c` | `float` | `-100..100` | `Key1.chromaKeyBgndLevel` | `20` (`0x41a00000`) |
| `0x0026` | `0x00020026` | `0x01a0` | `float` | `-100..100` | `Key1.chromaKeyFgndLevel` | `10` (`0x41200000`) |
| `0x0027` | `0x00020027` | `0x01a4` | `float` | `0..360` | `Key1.chromaKeyChromaAcc` | `160` (`0x43200000`) |
| `0x0028` | `0x00020028` | `0x01a8` | `float` | `0..100` | `Key1.chromaKeyChromaSup` | `3` (`0x40400000`) |
| `0x0029` | `0x00020029` | `0x01ac` | `float` | `0..100` | `Key1.keyHightLight` | `0` (`0x00000000`) |
| `0x002a` | `0x0002002a` | `0x01b0` | `float` | `0..100` | `Key1.keyLowLight` | `0` (`0x00000000`) |
| `0x002b` | `0x0002002b` | `0x01b4` | `uint` | `0..1` | `Key1.chromaBgnSuppress` | `0` (`0x00000000`) |
| `0x002c` | `0x0002002c` | `0x01b8` | `float` | `0..100` | `Key1.maskLeft` | `0` (`0x00000000`) |
| `0x002d` | `0x0002002d` | `0x01bc` | `float` | `0..100` | `Key1.maskRight` | `0` (`0x00000000`) |
| `0x002e` | `0x0002002e` | `0x01c0` | `float` | `0..100` | `Key1.maskTop` | `0` (`0x00000000`) |
| `0x002f` | `0x0002002f` | `0x01c4` | `float` | `0..100` | `Key1.maskBottom` | `0` (`0x00000000`) |
| `0x0030` | `0x00020030` | `0x01c8` | `uint` | `0..1` | `Key1.maskEnable` | `0` (`0x00000000`) |
| `0x0031` | `0x00020031` | `0x01cc` | `uint` | `0..1` | `Key2.keyerControlLift`, `Key2.keyerControlGain`, `Key2.keyerControlOpacity`, `Key2.keyerControlInvert`, `Key2.linearOpacity` | `0` (`0x00000000`) |
| `0x0032` | `0x00020032` | `0x01d0` | `uint` | `0..22` | - | `5` (`0x00000005`) |
| `0x0033` | `0x00020033` | `0x01d4` | `uint` | `0..22` | - | `0` (`0x00000000`) |
| `0x0034` | `0x00020034` | `0x01d8` | `float` | `0..100` | - | `100` (`0x42c80000`) |
| `0x0035` | `0x00020035` | `0x01dc` | `float` | `-100..100` | - | `0` (`0x00000000`) |
| `0x0036` | `0x00020036` | `0x01e0` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x0037` | `0x00020037` | `0x01e4` | `uint` | `0..2` | - | `3` (`0x00000003`) |
| `0x0038` | `0x00020038` | `0x01e8` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0039` | `0x00020039` | `0x01ec` | `uint` | `0..3` | - | `2` (`0x00000002`) |
| `0x003a` | `0x0002003a` | `0x01f0` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x003b` | `0x0002003b` | `0x01f4` | `float` | `0..360` | `Key2.keyerMatteHue` | `0` (`0x00000000`) |
| `0x003c` | `0x0002003c` | `0x01fc` | `float` | `0..100` | `Key2.keyerMatteSat` | `80` (`0x42a00000`) |
| `0x003d` | `0x0002003d` | `0x01f8` | `float` | `0..100` | `Key2.keyerMatteLuma` | `100` (`0x42c80000`) |
| `0x003e` | `0x0002003e` | `0x0200` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x003f` | `0x0002003f` | `0x0204` | `float` | `0..360` | `Key2.chromaBgnMatteHue` | `110` (`0x42dc0000`) |
| `0x0040` | `0x00020040` | `0x020c` | `float` | `0..100` | - | `80` (`0x42a00000`) |
| `0x0041` | `0x00020041` | `0x0208` | `float` | `0..100` | `Key2.chromaBgnMatteLuma` | `80` (`0x42a00000`) |
| `0x0042` | `0x00020042` | `0x0210` | `float` | `0..360` | `Key2.chromaKeyAcc` | `160` (`0x43200000`) |
| `0x0043` | `0x00020043` | `0x0214` | `float` | `-100..100` | `Key2.chromaKeyBgndLevel` | `20` (`0x41a00000`) |
| `0x0044` | `0x00020044` | `0x0218` | `float` | `-100..100` | `Key2.chromaKeyFgndLevel` | `10` (`0x41200000`) |
| `0x0045` | `0x00020045` | `0x021c` | `float` | `0..360` | `Key2.chromaKeyChromaAcc` | `160` (`0x43200000`) |
| `0x0046` | `0x00020046` | `0x0220` | `float` | `0..100` | `Key2.chromaKeyChromaSup` | `3` (`0x40400000`) |
| `0x0047` | `0x00020047` | `0x0224` | `float` | `0..100` | `Key2.keyHightLight` | `0` (`0x00000000`) |
| `0x0048` | `0x00020048` | `0x0228` | `float` | `0..100` | `Key2.keyLowLight` | `0` (`0x00000000`) |
| `0x0049` | `0x00020049` | `0x022c` | `uint` | `0..1` | `Key2.chromaBgnSuppress` | `0` (`0x00000000`) |
| `0x004a` | `0x0002004a` | `0x0230` | `float` | `0..100` | `Key2.maskLeft` | `0` (`0x00000000`) |
| `0x004b` | `0x0002004b` | `0x0234` | `float` | `0..100` | `Key2.maskRight` | `0` (`0x00000000`) |
| `0x004c` | `0x0002004c` | `0x0238` | `float` | `0..100` | `Key2.maskTop` | `0` (`0x00000000`) |
| `0x004d` | `0x0002004d` | `0x023c` | `float` | `0..100` | `Key2.maskBottom` | `0` (`0x00000000`) |
| `0x004e` | `0x0002004e` | `0x0240` | `uint` | `0..1` | `Key2.maskEnable` | `0` (`0x00000000`) |
| `0x004f` | `0x0002004f` | `0x0244` | `uint` | `0..1` | `TRANS BG` enable (`0`/`1`) | `1` (`0x00000001`) |
| `0x0050` | `0x00020050` | `0x0248` | `uint` | `0..1` | `Keyer 1 PVW` / Transition Next (`0`/`1`) | `0` (`0x00000000`) |
| `0x0051` | `0x00020051` | `0x024c` | `uint` | `0..1` | `Keyer 2 / PiP PVW` / Transition Next (`0`/`1`) | `0` (`0x00000000`) |
| `0x0052` | `0x00020052` | `0x0250` | `uint` | `0..1` | `DSK 1 PVW` (`0`/`1`) | `0` (`0x00000000`) |
| `0x0053` | `0x00020053` | `0x0254` | `uint` | `0..1` | `DSK 2 PVW` (`0`/`1`) | `0` (`0x00000000`) |
| `0x0054` | `0x00020054` | `0x0258` | `uint` | `0..1` | `Wipe REV` (Reverse direction `0`/`1`) | `0` (`0x00000000`) |
| `0x0055` | `0x00020055` | `0x025c` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0056` | `0x00020056` | `0x0260` | `uint` | `0..15` | **PGM Bus Source** (`0`=BKG, `1..4`=In1..4, `5`=Still) | `4` (`0x00000004`) |
| `0x0057` | `0x00020057` | `0x0264` | `uint` | `0..15` | **PVW Bus Source** (`0`=BKG, `1..4`=In1..4, `5`=Still) | `4` (`0x00000004`) |
| `0x0058` | `0x00020058` | `0x0268` | `uint` | `0..3` | **Transition Type** (`0`=Mix, `1`=Wipe) | `0` (`0x00000000`) |
| `0x0059` | `0x00020059` | `0x0578` | `uint` | `1..1000` | `Keyer 1` On-Air / Program (`0`/`1`) | `0` (`0x00000000`) |
| `0x005a` | `0x0002005a` | `0x026c` | `uint` | `0..1` | `Keyer 2 / PiP` On-Air / Program (`0`/`1`) | `0` (`0x00000000`) |
| `0x005b` | `0x0002005b` | `0x0270` | `uint` | `0..1` | `DSK1.keyerControlLift`, `DSK1.keyerControlGain`, `DSK1.keyerControlOpacity`, `DSK1.keyerControlInvert`, `DSK1.linearOpacity` — `DSK 1` (**Logo On/Off**) On-Air (`0`/`1`) | `0` (`0x00000000`) |
| `0x005c` | `0x0002005c` | `0x0274` | `uint` | `0..22` | `DSK 2` On-Air (`0`/`1`) | `1` (`0x00000001`) |
| `0x005d` | `0x0002005d` | `0x0278` | `uint` | `0..22` | - | `2` (`0x00000002`) |
| `0x005e` | `0x0002005e` | `0x027c` | `float` | `0..100` | - | `100` (`0x42c80000`) |
| `0x005f` | `0x0002005f` | `0x0280` | `float` | `-100..100` | - | `0` (`0x00000000`) |
| `0x0060` | `0x00020060` | `0x0284` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x0061` | `0x00020061` | `0x0288` | `uint` | `0..2` | - | `1` (`0x00000001`) |
| `0x0062` | `0x00020062` | `0x028c` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0063` | `0x00020063` | `0x0290` | `uint` | `0..3` | - | `1` (`0x00000001`) |
| `0x0064` | `0x00020064` | `0x0294` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0065` | `0x00020065` | `0x0298` | `float` | `0..360` | `DSK1.keyerMatteHue` | `0` (`0x00000000`) |
| `0x0066` | `0x00020066` | `0x02a0` | `float` | `0..100` | `DSK1.keyerMatteSat` | `80` (`0x42a00000`) |
| `0x0067` | `0x00020067` | `0x029c` | `float` | `0..100` | `DSK1.keyerMatteLuma` | `100` (`0x42c80000`) |
| `0x0068` | `0x00020068` | `0x02d4` | `float` | `0..100` | `DSK1.maskLeft` | `0` (`0x00000000`) |
| `0x0069` | `0x00020069` | `0x02d8` | `float` | `0..100` | `DSK1.maskRight` | `0` (`0x00000000`) |
| `0x006a` | `0x0002006a` | `0x02dc` | `float` | `0..100` | `DSK1.maskTop` | `0` (`0x00000000`) |
| `0x006b` | `0x0002006b` | `0x02e0` | `float` | `0..100` | `DSK1.maskBottom` | `0` (`0x00000000`) |
| `0x006c` | `0x0002006c` | `0x02e4` | `uint` | `0..1` | `DSK1.maskEnable` | `0` (`0x00000000`) |
| `0x006d` | `0x0002006d` | `0x02e8` | `uint` | `0..1` | `DSK2.keyerControlLift`, `DSK2.keyerControlGain`, `DSK2.keyerControlOpacity`, `DSK2.keyerControlInvert`, `DSK2.linearOpacity` | `0` (`0x00000000`) |
| `0x006e` | `0x0002006e` | `0x02ec` | `uint` | `0..22` | - | `0` (`0x00000000`) |
| `0x006f` | `0x0002006f` | `0x02f0` | `uint` | `0..22` | - | `0` (`0x00000000`) |
| `0x0070` | `0x00020070` | `0x02f4` | `float` | `0..100` | - | `100` (`0x42c80000`) |
| `0x0071` | `0x00020071` | `0x02f8` | `float` | `-100..100` | - | `0` (`0x00000000`) |
| `0x0072` | `0x00020072` | `0x02fc` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x0073` | `0x00020073` | `0x0300` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0074` | `0x00020074` | `0x0304` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0075` | `0x00020075` | `0x0308` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0076` | `0x00020076` | `0x030c` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0077` | `0x00020077` | `0x0310` | `float` | `0..360` | `DSK2.keyerMatteHue` | `0` (`0x00000000`) |
| `0x0078` | `0x00020078` | `0x0318` | `float` | `0..100` | `DSK2.keyerMatteSat` | `80` (`0x42a00000`) |
| `0x0079` | `0x00020079` | `0x0314` | `float` | `0..100` | `DSK2.keyerMatteLuma` | `100` (`0x42c80000`) |
| `0x007a` | `0x0002007a` | `0x034c` | `float` | `0..100` | `DSK2.maskLeft` | `0` (`0x00000000`) |
| `0x007b` | `0x0002007b` | `0x0350` | `float` | `0..100` | `DSK2.maskRight` | `0` (`0x00000000`) |
| `0x007c` | `0x0002007c` | `0x0354` | `float` | `0..100` | `DSK2.maskTop` | `0` (`0x00000000`) |
| `0x007d` | `0x0002007d` | `0x0358` | `float` | `0..100` | `DSK2.maskBottom` | `0` (`0x00000000`) |
| `0x007e` | `0x0002007e` | `0x035c` | `uint` | `0..1` | `DSK2.maskEnable` | `0` (`0x00000000`) |
| `0x007f` | `0x0002007f` | `0x0360` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0080` | `0x00020080` | `0x0364` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0081` | `0x00020081` | `0x0368` | `uint` | - | - | `0` (`0x00000000`) |
| `0x0082` | `0x00020082` | `0x036c` | `float` | `0..360` | `busMatteHue` | `0` (`0x00000000`) |
| `0x0083` | `0x00020083` | `0x0374` | `float` | `0..100` | `busMatteSat` | `80` (`0x42a00000`) |
| `0x0084` | `0x00020084` | `0x0370` | `float` | `0..100` | `busMatteLuma` | `100` (`0x42c80000`) |
| `0x0085` | `0x00020085` | `0x03a0` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0086` | `0x00020086` | `0x03a4` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0087` | `0x00020087` | `0x03a8` | `float` | `0..1` | - | `0` (`0x00000000`) |
| `0x0088` | `0x00020088` | `0x0798` | `uint` | `0..27` | - | `0` (`0x00000000`) |
| `0x0089` | `0x00020089` | `0x079c` | `uint` | `0..27` | - | `5` (`0x00000005`) |
| `0x008a` | `0x0002008a` | `0x07a0` | `uint` | `0..27` | - | `0` (`0x00000000`) |
| `0x008b` | `0x0002008b` | `0x07a4` | `uint` | `0..27` | - | `0` (`0x00000000`) |
| `0x008c` | `0x0002008c` | `0x07a8` | `uint` | `0..27` | **FTB Enable** (`0`/`1`) | `0` (`0x00000000`) |
| `0x008d` | `0x0002008d` | `0x07ac` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x008e` | `0x0002008e` | `0x07b8` | `uint` | `0..1` | `PiP1.pinpX`, `PiP1.pinpY` | `0` (`0x00000000`) |
| `0x008f` | `0x0002008f` | `0x07bc` | `float` | `0..0` | - | `0.2` (`0x3e4ccccd`) |
| `0x0090` | `0x00020090` | `0x07c0` | `float` | `0..0` | - | `0.1` (`0x3dcccccd`) |
| `0x0091` | `0x00020091` | `0x07c4` | `float` | `0..0` | - | `0` (`0x00000000`) |
| `0x0092` | `0x00020092` | `0x07d0` | `float` | `0..0` | - | `0` (`0x00000000`) |
| `0x0093` | `0x00020093` | `0x07e0` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x0094` | `0x00020094` | `0x07e4` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x0095` | `0x00020095` | `0x07e8` | `float` | `0..16` | `PiP1.pinpZ` | `0.4` (`0x3ecccccd`) |
| `0x0096` | `0x00020096` | `0x07f0` | `float` | `0..100` | `PiP1.pinpCropSize` | `0` (`0x00000000`) |
| `0x0097` | `0x00020097` | `0x07f4` | `float` | `0..100` | `PiP1.pinpCropLeft` | `0` (`0x00000000`) |
| `0x0098` | `0x00020098` | `0x07f8` | `float` | `0..100` | `PiP1.pinpCropRight` | `0` (`0x00000000`) |
| `0x0099` | `0x00020099` | `0x07fc` | `float` | `0..100` | `PiP1.pinpCropTop` | `0` (`0x00000000`) |
| `0x009a` | `0x0002009a` | `0x0800` | `float` | `0..100` | `PiP1.pinpCropBottom` | `0` (`0x00000000`) |
| `0x009b` | `0x0002009b` | `0x0804` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x009c` | `0x0002009c` | `0x0808` | `float` | `0..100` | `PiP1.pinpBorderSize` | `0` (`0x00000000`) |
| `0x009d` | `0x0002009d` | `0x080c` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x009e` | `0x0002009e` | `0x0810` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x009f` | `0x0002009f` | `0x0814` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00a0` | `0x000200a0` | `0x0818` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00a1` | `0x000200a1` | `0x081c` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00a2` | `0x000200a2` | `0x0820` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x00a3` | `0x000200a3` | `0x0824` | `float` | `0..360` | `PiP1.pinpBorderHue` | `0` (`0x00000000`) |
| `0x00a4` | `0x000200a4` | `0x082c` | `float` | `0..100` | `PiP1.pinpBorderSat` | `80` (`0x42a00000`) |
| `0x00a5` | `0x000200a5` | `0x0828` | `float` | `0..100` | `PiP1.pinpBorderLuma` | `100` (`0x42c80000`) |
| `0x00a6` | `0x000200a6` | `0x0830` | `uint` | `0..1` | `PiP2.pinpX`, `PiP2.pinpY` | `0` (`0x00000000`) |
| `0x00a7` | `0x000200a7` | `0x0834` | `float` | `0..0` | `pinpLiteX` | `0.25` (`0x3e800000`) |
| `0x00a8` | `0x000200a8` | `0x0838` | `float` | `0..0` | - | `0` (`0x00000000`) |
| `0x00a9` | `0x000200a9` | `0x083c` | `float` | `0..0` | - | `0` (`0x00000000`) |
| `0x00aa` | `0x000200aa` | `0x0848` | `float` | `0..0` | - | `0` (`0x00000000`) |
| `0x00ab` | `0x000200ab` | `0x0858` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x00ac` | `0x000200ac` | `0x085c` | `float` | `0..16` | - | `1` (`0x3f800000`) |
| `0x00ad` | `0x000200ad` | `0x0860` | `float` | `0..16` | `PiP2.pinpZ` | `1` (`0x3f800000`) |
| `0x00ae` | `0x000200ae` | `0x0868` | `float` | `0..100` | `PiP2.pinpCropSize`, `pinpLiteCropSize` | `0` (`0x00000000`) |
| `0x00af` | `0x000200af` | `0x086c` | `float` | `0..100` | `PiP2.pinpCropLeft`, `pinpLiteCropLeft` | `0` (`0x00000000`) |
| `0x00b0` | `0x000200b0` | `0x0870` | `float` | `0..100` | `PiP2.pinpCropRight`, `pinpLiteCropRight` | `0` (`0x00000000`) |
| `0x00b1` | `0x000200b1` | `0x0874` | `float` | `0..100` | `PiP2.pinpCropTop`, `pinpLiteCropTop` | `0` (`0x00000000`) |
| `0x00b2` | `0x000200b2` | `0x0878` | `float` | `0..100` | `PiP2.pinpCropBottom`, `pinpLiteCropBottom` | `0` (`0x00000000`) |
| `0x00b3` | `0x000200b3` | `0x087c` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00b4` | `0x000200b4` | `0x0880` | `float` | `0..100` | `PiP2.pinpBorderSize`, `pinpLiteBorderSize` | `0` (`0x00000000`) |
| `0x00b5` | `0x000200b5` | `0x0884` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00b6` | `0x000200b6` | `0x0888` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00b7` | `0x000200b7` | `0x088c` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00b8` | `0x000200b8` | `0x0890` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00b9` | `0x000200b9` | `0x0894` | `float` | `0..100` | - | `0` (`0x00000000`) |
| `0x00ba` | `0x000200ba` | `0x0898` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x00bb` | `0x000200bb` | `0x089c` | `float` | `0..360` | `PiP2.pinpBorderHue`, `pinpLiteBorderHue` | `0` (`0x00000000`) |
| `0x00bc` | `0x000200bc` | `0x08a4` | `float` | `0..100` | `PiP2.pinpBorderSat`, `pinpLiteBorderSat` | `80` (`0x42a00000`) |
| `0x00bd` | `0x000200bd` | `0x08a0` | `float` | `0..100` | `PiP2.pinpBorderLuma`, `pinpLiteBorderLuma` | `100` (`0x42c80000`) |

> **Tambahan Live FW `1.7.0.7` pada `S02` (tidak ada di tabel statis `0.9.7.6`):** `0x00be` (`val=0` / `0x00000000`), `0x00bf` (`val=0` / `0x00000000`), `0x00c2` (`val=0` / `0x00000000`), `0x00c3` (`val=0` / `0x00000000`)

### Section `S03` — `Input`
- **Pengalamatan Terindeks:** `ctrl_id = (input_0based << 4) | sub_ctrl` (`input_0based = 0..15`, stride raw struct `0x5c` per input).
- **10 Sub-Kontrol per Input (Template `input_0based = 0` / Input 1):**
| Sub ID | Contoh Control ID (`In 1`) | Full CID (`In 1`) | Tipe | Rentang | Properti / Keterangan | Live In1..In4 (`10.10.10.92`) |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x00` | `0x0000` | `0x00030000` | `float` | `0..100` | `Input1.BlackLevel` | `0 / 0 / 0 / 0` |
| `0x01` | `0x0001` | `0x00030001` | `float` | `0..16` | `Input1.ChromaGain` | `1 / 1 / 1 / 1` |
| `0x02` | `0x0002` | `0x00030002` | `float` | `0..100` | `Input1.WhiteClip` | `100 / 100 / 91 / 90` |
| `0x03` | `0x0003` | `0x00030003` | `uint` | `0..1` | - | `0 / 0 / 0 / 0` |
| `0x04` | `0x0004` | `0x00030004` | `uint` | `0..3` | - | `0 / 0 / 0 / 0` |
| `0x05` | `0x0005` | `0x00030005` | `uint` | `0..3` | `Input1.FreezeMode` | `0 / 0 / 0 / 0` |
| `0x06` | `0x0006` | `0x00030006` | `uint` | `0..2` | `Input1.FrameMode` | `0 / 0 / 0 / 0` |
| `0x07` | `0x0007` | `0x00030007` | `uint` | `0..16` | `inputsRemapping` | `1 / 2 / 3 / 4` |
| `0x08` | `0x0008` | `0x00030008` | `uint` | - | - | `0 / 0 / 0 / 0` |
| `0x09` | `0x0009` | `0x00030009` | `uint` | - | - | `0 / 0 / 0 / 0` |

### Section `S04` — `Crosspoint`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00040000` | `0x0e68` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0001` | `0x00040001` | `0x0e70` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0002` | `0x00040002` | `0x0e78` | `uint` | `0..1` | `bEnableRemapping` | `1` (`0x00000001`) |

> **Tambahan Live FW `1.7.0.7` pada `S04` (tidak ada di tabel statis `0.9.7.6`):** `0x0003` (`val=0` / `0x00000000`), `0x0004` (`val=1` / `0x00000001`), `0x0005` (`val=18` / `0x00000012`), `0x0006` (`val=1` / `0x00000001`), `0x0007` (`val=60` / `0x0000003c`), `0x0008` (`val=0` / `0x00000000`), `0x0009` (`val=0` / `0x00000000`), `0x000a` (`val=0` / `0x00000000`), `0x000b` (`val=0` / `0x00000000`), `0x000c` (`val=0` / `0x00000000`), `0x000d` (`val=0` / `0x00000000`), `0x000e` (`val=0` / `0x00000000`), `0x000f` (`val=0` / `0x00000000`)

### Section `S05` — `Output`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00050000` | `0x0e7c` | `uint` | `0..23` | - | `0` (`0x00000000`) |
| `0x0001` | `0x00050001` | `0x0e80` | `uint` | `0..23` | - | `0` (`0x00000000`) |
| `0x0002` | `0x00050002` | `0x0e84` | `uint` | `0..23` | - | `0` (`0x00000000`) |
| `0x0003` | `0x00050003` | `0x0e88` | `uint` | `0..23` | - | `0` (`0x00000000`) |
| `0x0004` | `0x00050004` | `0x0e8c` | `uint` | `0..5` | `outputMultiImageMode` | `1` (`0x00000001`) |
| `0x0005` | `0x00050005` | `0x0e90` | `uint` | `0..24` | `multiImageMain1Source` | `22` (`0x00000016`) |
| `0x0006` | `0x00050006` | `0x0e94` | `uint` | `0..24` | `multiImageMain2Source` | `21` (`0x00000015`) |
| `0x0007` | `0x00050007` | `0x0e98` | `uint` | `0..24` | - | `19` (`0x00000013`) |
| `0x0008` | `0x00050008` | `0x0e9c` | `uint` | `0..24` | - | `20` (`0x00000014`) |
| `0x0009` | `0x00050009` | `0x0ea0` | `uint` | `0..1` | `outputMultiImageTransp_labels` | `0` (`0x00000000`) |
| `0x000a` | `0x0005000a` | `0x0ea4` | `uint` | `0..1` | `outputMultiImageAutoNum` | `0` (`0x00000000`) |
| `0x000b` | `0x0005000b` | `0x0ea8` | `uint` | `0..1` | `outputMultiImageLabelInfo` | `0` (`0x00000000`) |
| `0x000c` | `0x0005000c` | `0xfffff` | `uint` | - | - | - |
| `0x000d` | `0x0005000d` | `0xfffff` | `uint` | - | - | - |
| `0x000e` | `0x0005000e` | `0xfffff` | `uint` | - | - | - |
| `0x000f` | `0x0005000f` | `0x0eb4` | `uint` | `0..27` | `outputHdmiSelect` | `21` (`0x00000015`) |
| `0x0010` | `0x00050010` | `0x0ebc` | `uint` | `0..27` | `outputSDI1` | `25` (`0x00000019`) |
| `0x0011` | `0x00050011` | `0x0ec0` | `uint` | `0..27` | `outputSDI2` | `21` (`0x00000015`) |
| `0x0012` | `0x00050012` | `0x0ec4` | `uint` | `0..1` | `gpioutEnable` | `0` (`0x00000000`) |
| `0x0013` | `0x00050013` | `0x0ec8` | `uint` | `0..1` | `gpioutMode` | `0` (`0x00000000`) |
| `0x0014` | `0x00050014` | `0x0ecc` | `uint` | `0..16` | `gpioutSrc` | `1` (`0x00000001`) |
| `0x0015` | `0x00050015` | `0x0ed0` | `uint` | `0..99` | `gpioutDelay` | `0` (`0x00000000`) |
| `0x0016` | `0x00050016` | `0x0ed4` | `uint` | `1..9` | `gpioutWidth` | `1` (`0x00000001`) |
| `0x0017` | `0x00050017` | `0x0eb8` | `uint` | `0..27` | `hdmiOut1080Mode` | `1` (`0x00000001`) |
| `0x0018` | `0x00050018` | `0x0ed8` | `uint` | `0..1` | `tallyMode` | `0` (`0x00000000`) |

### Section `S06` — `Audio`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00060000` | `0x0edc` | `uint` | `0..1` | `audioSource` | `0` (`0x00000000`) |
| `0x0001` | `0x00060001` | `0x0ee0` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0002` | `0x00060002` | `0x0ee4` | `uint` | `0..2` | `currentDelegateName`, `audioMode` | `2` (`0x00000002`) |
| `0x0003` | `0x00060003` | `0x0ee8` | `uint` | `0..2` | `audioLevel` | `0` (`0x00000000`) |
| `0x0004` | `0x00060004` | `0x0eec` | `uint` | `0..1` | `SDI1AudioEnable` | `1` (`0x00000001`) |
| `0x0005` | `0x00060005` | `0x0ef0` | `uint` | `0..1` | `SDI2AudioEnable` | `1` (`0x00000001`) |
| `0x0006` | `0x00060006` | `0x0ef4` | `uint` | `0..1` | `HDMI1AudioEnable` | `1` (`0x00000001`) |
| `0x0007` | `0x00060007` | `0x0ef8` | `uint` | `0..1` | - | `0` (`0x00000000`) |

> **Tambahan Live FW `1.7.0.7` pada `S06` (tidak ada di tabel statis `0.9.7.6`):** `0x0008` (`val=0` / `0x00000000`), `0x0009` (`val=0` / `0x00000000`)

### Section `S07` — `Transition`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00070000` | `0x0f18` | `uint` | `0..8` | M/E Transition Action (`0`=AutoDone, `1`=AutoRun, `5`=Cut) | `8` (`0x00000008`) |
| `0x0001` | `0x00070001` | `0x0f10` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0002` | `0x00070002` | `0x0f14` | `uint` | `0..4` | M/E Transition State (`0`=Idle, `2`=Running, `3`=Complete) | `0` (`0x00000000`) |
| `0x0003` | `0x00070003` | `0x0f00` | `uint` | `0..9999` | `meDuration` | `29` (`0x0000001d`) |
| `0x0004` | `0x00070004` | `0x0f04` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0005` | `0x00070005` | `0x0f38` | `uint` | `0..8` | DSK Transition Action (`0`/`1`=Auto, `5`=Cut) | `8` (`0x00000008`) |
| `0x0006` | `0x00070006` | `0x0f30` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0007` | `0x00070007` | `0x0f34` | `uint` | `0..4` | DSK Transition State (`2`=Running) | `0` (`0x00000000`) |
| `0x0008` | `0x00070008` | `0x0f20` | `uint` | `0..9999` | `dskDuration` | `15` (`0x0000000f`) |
| `0x0009` | `0x00070009` | `0x0f24` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000a` | `0x0007000a` | `0x0f58` | `uint` | `0..8` | FTB Transition Action (`0`/`1`=Auto, `5`=Cut) | `8` (`0x00000008`) |
| `0x000b` | `0x0007000b` | `0x0f50` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x000c` | `0x0007000c` | `0x0f54` | `uint` | `0..4` | FTB Transition State (`2`=Running) | `0` (`0x00000000`) |
| `0x000d` | `0x0007000d` | `0x0f40` | `uint` | `0..9999` | `ftbDuration` | `60` (`0x0000003c`) |
| `0x000e` | `0x0007000e` | `0x0f44` | `uint` | `0..1` | - | `0` (`0x00000000`) |

### Section `S08` — `UserMem`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x00080000` | `0x0f5c` | `uint` | `1..999` | `userMemSelect`, `userMemSelectIndex`, `userMemSelectName` — UserMem Slot (`1..999`, `1000`=SaveSystem, `0xFFFFFFFF`=FactoryDefault) | `1` (`0x00000001`) |
| `0x0001` | `0x00080001` | `0x0f60` | `uint` | `0..3` | - | `0` (`0x00000000`) |
| `0x0002` | `0x00080002` | `0x0f64` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0003` | `0x00080003` | `0x0f68` | `uint` | `0..4` | UserMem Action (`1`=Load, `2`=Store, `3`=Delete) | `0` (`0x00000000`) |
| `0x0004` | `0x00080004` | `0x0fec` | `uint` | `0..10000` | - | `2` (`0x00000002`) |
| `0x0005` | `0x00080005` | `0x0ff0` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0006` | `0x00080006` | `0x0ff4` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0007` | `0x00080007` | `0x0ff8` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0008` | `0x00080008` | `0x0ffc` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0009` | `0x00080009` | `0x1000` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000a` | `0x0008000a` | `0x1004` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000b` | `0x0008000b` | `0x1008` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000c` | `0x0008000c` | `0x100c` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000d` | `0x0008000d` | `0x1010` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000e` | `0x0008000e` | `0x1014` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x000f` | `0x0008000f` | `0x1038` | `uint` | `0..1` | - | `0` (`0x00000000`) |
| `0x0010` | `0x00080010` | `0x103c` | `uint` | `0..1` | - | `0` (`0x00000000`) |

### Section `S09` — `UserMemMask`
- **Format Bitmask (`32 × uint32_le`):** `word_idx = slot >> 5` (`0x0000..0x001f`), `bit = slot & 31` (mendukung slot `0..1023`).
- **Slot Aktif Live (`10.10.10.92`):** Total `3` slot terisi -> `[1, 2, 999]`.

| Word ID | Full CID | Nilai Live (`uint32`) | Hex | Slot Range |
| :--- | :--- | ---: | :--- | :--- |
| `0x0000` | `0x00090000` | `6` | `0x00000006` | Slot `0..31` |
| `0x0001` | `0x00090001` | `0` | `0x00000000` | Slot `32..63` |
| `0x001f` | `0x0009001f` | `128` | `0x00000080` | Slot `992..1023` |

### Section `S10` — `Still`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x000a0000` | `0x1040` | `uint` | `0..500` | `stillSelect`, `stillSelectIndex`, `stillSelectName` | `2` (`0x00000002`) |
| `0x0001` | `0x000a0001` | `0x1044` | `uint` | `0..5` | `stillBufSource` | `4` (`0x00000004`) |
| `0x0002` | `0x000a0002` | `0x1048` | `uint` | `0..4` | `connectStr`, `StillStore` — Still Action (`1`=Load, `2`=Save, `3`=Grab, `4`=Delete) | `0` (`0x00000000`) |
| `0x0003` | `0x000a0003` | `0x104c` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0004` | `0x000a0004` | `0x1050` | `uint` | `0..4` | - | `0` (`0x00000000`) |
| `0x0005` | `0x000a0005` | `0x10d4` | `uint` | `0..10000` | - | `0` (`0x00000000`) |

### Section `S11` — `StillMask`
- **Format Bitmask (`32 × uint32_le`):** `word_idx = slot >> 5` (`0x0000..0x001f`), `bit = slot & 31` (mendukung slot `0..1023`).
- **Slot Aktif Live (`10.10.10.92`):** Total `56` slot terisi -> `[1, 2, 3, 4, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23]` ....

| Word ID | Full CID | Nilai Live (`uint32`) | Hex | Slot Range |
| :--- | :--- | ---: | :--- | :--- |
| `0x0000` | `0x000b0000` | `4294966174` | `0xfffffb9e` | Slot `0..31` |
| `0x0001` | `0x000b0001` | `536870907` | `0x1ffffffb` | Slot `32..63` |

### Section `S12` — `Stream`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x000c0000` | `0x1174` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0001` | `0x000c0001` | `0x1178` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0002` | `0x000c0002` | `0x117c` | `uint` | `0..3` | `streamSize` | `0` (`0x00000000`) |

### Section `S13` — `Clip`
| Control ID | Full CID | Raw Off | Tipe | Rentang | Properti Resmi / Keterangan Verified | Nilai Live SE-650 |
| :--- | :--- | :--- | :---: | :--- | :--- | :--- |
| `0x0000` | `0x000d0000` | `0x10d8` | `uint` | `0..999` | `clipSelect`, `clipSelectIndex`, `clipSelectName` | `18` (`0x00000012`) |
| `0x0001` | `0x000d0001` | `0x10dc` | `uint` | `0..5` | - | `0` (`0x00000000`) |
| `0x0002` | `0x000d0002` | `0x10e0` | `uint` | `0..3` | Clip Action (`3`=Delete di `FUN_0041ff20`) | `0` (`0x00000000`) |
| `0x0003` | `0x000d0003` | `0x10e4` | `uint` | `0..2` | - | `0` (`0x00000000`) |
| `0x0004` | `0x000d0004` | `0x10e8` | `uint` | `0..4` | - | `0` (`0x00000000`) |
| `0x0005` | `0x000d0005` | `0x116c` | `uint` | `0..10000` | - | `0` (`0x00000000`) |
| `0x0006` | `0x000d0006` | `0x1170` | `uint` | `0..999` | `curclipFrame`, `totalclipFrames` | `3932219` (`0x003c003b`) |

> **Tambahan Live FW `1.7.0.7` pada `S13` (tidak ada di tabel statis `0.9.7.6`):** `0x0007` (`val=0` / `0x00000000`), `0x0008` (`val=28` / `0x0000001c`), `0x0009` (`val=14` / `0x0000000e`)

### Section `S14` — `ClipMask`
- **Format Bitmask (`32 × uint32_le`):** `word_idx = slot >> 5` (`0x0000..0x001f`), `bit = slot & 31` (mendukung slot `0..1023`).
- **Slot Aktif Live (`10.10.10.92`):** Total `9` slot terisi -> `[11, 12, 13, 14, 15, 16, 17, 18, 19]`.

| Word ID | Full CID | Nilai Live (`uint32`) | Hex | Slot Range |
| :--- | :--- | ---: | :--- | :--- |
| `0x0000` | `0x000e0000` | `1046528` | `0x000ff800` | Slot `0..31` |
| `0x0001` | `0x000e0001` | `0` | `0x00000000` | Slot `32..63` |

---

## Bab 8: State Machine Kontrol Panel & Command Senders

Di dalam `SwitcherImageImEx_v0.9.7.6.exe`, tombol-tombol panel tidak sekadar menulis satu register secara buta, melainkan menjalankan state machine melalui pasangan `FUN_0040a660` (read wrapper) dan `FUN_0040a670` (write + TX DVIP):

1. **`transitionCutSend` (`0x40bd80`):** Menulis `S07:0x0000 = 5` (Cut M/E).
2. **`transitionAutoSend` (`0x40bdb0`):** Membaca `S07:0x0002` (M/E State); jika `== 2` (sedang berjalan) tulis `S07:0x0000 = 0` (stop/cancel), selain itu tulis `S07:0x0000 = 1` (mulai Auto transition sesuai `S07:0x0003` `meDuration`).
3. **`tBarValueSend(double v)` (`0x40c7a0`):** Menulis `float32(v)` ke `S02:0x0001` (`0.0..100.0`).
4. **`keyerControlCommandSend(KeyControlEnum)` (`0x40ba50`):** Mengambil keyer delegasi aktif dari `0x40a800` (Key 1 base wrapper `0x3b4`, Key 2 `0x594`, DSK 1 `0x824`, DSK 2 `0xa04`) dan meng-toggle parameter Linear/Luma/Chroma/Matte/Top/Self/Split/PinP/On.
5. **`transitionControlCommandSend(TransitionControlEnum)` (`0x40bc10`):**
   - `0..8`: Toggle `TRANS BG` (`S02:0x004f`), `KEY1_PGM` (`0x59`), `KEY2_PGM` (`0x5a`), `KEY1_PVW` (`0x50`), `KEY2_PVW` (`0x51`), Priority, Trans PVW, Reverse (`0x54`), Normal/Rev.
   - `9, 10, 11`: Mengatur `S02:0x0058` (`Transition Type`) ke `0` (Mix), `1` (Wipe), `2` (Clip).
6. **`dskTransitionCommandSend(DskTransitionEnum)` (`0x40be10`):** *(Akar masalah tombol DSK Auto!)*
   - `0` (`DSK_0_PGM`): Toggle `S02:0x005b` (DSK1 PGM) **DAN** `S02:0x0052` (DSK1 PVW).
   - `1` (`DSK_1_PGM`): Toggle `S02:0x005c` (DSK2 PGM) **DAN** `S02:0x0053` (DSK2 PVW).
   - `2` (`DSK_0_PVW`): Toggle `S02:0x0052`. `3` (`DSK_1_PVW`): Toggle `S02:0x0053`.
   - `4` (`CUT`): Menulis `S07:0x0005 = 5` (DSK Engine Cut).
   - `5` (`AUTO_TRANS`): Jika `S07:0x0007 == 2` tulis `S07:0x0005 = 0`, else jika (`S02:0x0052 != 0` atau `S02:0x0053 != 0`) tulis **`S07:0x0005 = 1`**. *(Artinya DSK Auto hanya mau berjalan bila minimal satu DSK PVW `S02:0x52`/`0x53` bernilai `1` dan trigger dikirim ke engine `S07:0x0005`, bukan `S07:0x0000`!)*
7. **`ftbCommandSend(FTBEnum)` (`0x40bfa0`):** *(Akar masalah tombol FTB!)*
   - `0` (`FTB_ENABLE`): Toggle `S02:0x008c` (`FTB Enable`), dan bila dimatikan langsung reset `S07:0x000a = 0`.
   - `1` (`FTB_FTB`): Hanya aktif jika `S02:0x008c != 0`! Jika `S07:0x000c == 2` tulis `S07:0x000a = 0`, selain itu tulis **`S07:0x000a = 1`** (menggunakan durasi `S07:0x000d` `ftbDuration`).
8. **`saveSystemMemory` (`0x425ce0`) & `loadFactoryDefault` (`0x425be0`):**
   - Save System: `S08:0x0000 = 1000`, trigger `S08:0x0003 = 2` (Store).
   - Factory Default: `S08:0x0000 = 0xFFFFFFFF`, trigger `S08:0x0003 = 1` (Load).

---

## Bab 9: Protokol Command Port (`rt_port + 1`, Lengkap `cmd = 0..21`)

### Framing Paket (`FUN_00405c00`, `FUN_00429d30`)
```text
+------------------+------------------+-----------------------------------+
| uint32_le length | uint32_le cmd_id | Payload argumen uint32_le & raw   |
+------------------+------------------+-----------------------------------+
```

### Tabel Lengkap `22` Handler di `merlin1_processor` (`0x0322c0..0x032314`)
| `cmd_id` | Fungsi | Request Payload (`uint32_le`) | Response & Protokol Lanjutan |
| :---: | :--- | :--- | :--- |
| `0` (`0x00`) | Internal Status (`0x33ed4`) | Internal | Sinkronisasi internal |
| `1` (`0x01`) | Internal Ack (`0x33e74`) | Internal | Sinkronisasi internal |
| `2` (`0x02`) | **Open Still / Clip Frame** | `[slot, mode]` (`0`=Read, `1`=Write) | Lanjut `cmd=5` (read) atau `cmd=6` (write) + `cmd=4`. Clip pakai `slot = (frame<<16)\|(1000+clip)`. |
| `3` (`0x03`) | **Open Mini-Pic Write** | `[file_type, slot, 1]` (`1`=Still, `2`=Clip) | Lanjut chunk `cmd=6` (max `4000` B) + `cmd=4`. |
| `4` (`0x04`) | **Close / Commit File** | *(kosong, `length=8`)* | Wajib delay **`50 ms`** setelah chunk `cmd=6` Still sebelum mengirim `cmd=4`. |
| `5` (`0x05`) | **Read Chunk** | `[req_bytes]` (`4000`) | Reply `[len, ok, chunk_size, ...raw]`. Ulangi sampai `chunk_size <= 0`. |
| `6` (`0x06`) | **Write Chunk** | `[chunk_size, chunk_idx, ...raw]` | Max `16384` B (Still) / `4000` B (Mini/Names). ACK `resp[8:12] == chunk_idx`. |
| `7` (`0x07`) | **No-Op** (`0x327f8`) | - | Handler kosong |
| `8` (`0x08`) | **Read Mini-Pic** | `[file_type, slot]` (`1`=Still, `2`=Clip) | Reply paket tunggal `20,748` B (`0x510c`), gambar `20,736` B mulai offset `12`. |
| `9`, `10` | Internal Aux (`0x45ac0`, `0x4593c`) | Internal | Fungsi bantu internal |
| `11` (`0x0b`) | **Get Name** | `[file_type, slot]` (`0`=Mem, `1`=Still, `2`=Clip) | Byte `8` = `char_count`, offset `12..` = UTF-16LE string. |
| `12` (`0x0c`) | **Set Name** | `[file_type, slot, char_count (max 12), ...utf16le]` | String di-pad nol kelipatan 4 bytes. |
| `13` (`0x0d`) | **Get User Mem `.mem`** | `[slot]` (`1..999`) | Reply `[len, ok, ...raw_bytes]` (`4,868` B di FW `1.5.0.6`, `4,916` B di FW `1.7.0.7`). |
| `14` (`0x0e`) | **Store User Mem `.mem`** | `[slot, ...raw_bytes]` | Menulis `/home/se1200/user_data/mems/dv%03d.mem`. |
| `15` (`0x0f`) | **Stream Control** | `[action, 0]` (`1`=Start, `2`=Stop) | Kontrol `merlin_streamer` GStreamer MJPEG. |
| `16` (`0x10`) | **Store Software File** | Chunked upload paket firmware | Menulis `/home/se1200/software/v%d.%d.%d.%d/%s`. |
| `17` (`0x11`) | **Install Software Upgrade** | `[ver_num]` | Memicu eksekusi upgrade `install.sh`. |
| `18` (`0x12`) | **Get/Store Input Names** | `[idx, mode]` (`0`=Read, `1`=Write) | `idx=0`: `input_names.mem`, `idx>0`: `input_names%03d.mem`. Pakai loop `cmd=5`/`cmd=6` + `cmd=4`. |
| `19` (`0x13`) | **Recorder Command** | `[rec_cmd]` | `Recorder Command: %d` (HS-1300 SD recorder). |
| `20` (`0x14`) | **Chroma Keyer Auto** | `[keyer_idx]` (`0`=Key1 jika `delegate==2`, else `1`=Key2) | Memicu `chroma_keyer_auto_setup`; refresh Chroma props setelah `1800 ms`. |
| `21` (`0x15`) | **Send OSD Menu Command** | `[menu_cmd]` | Mengirim perintah menu OSD langsung ke dispatcher `0x0442bc`. |

### Prosedur Upload Clip / Stinger (`FUN_0041ff20`, `doClipsTransport`)
1. Kirim `S13:0x0002 = 3` (hapus clip pada slot `clip_num`), polling sampai nilainya kembali `0`.
2. Loop setiap frame `.pic` (`frame_idx = 0, 1, ...`):
   - Open Write `cmd=2` dengan `slot_arg = (frame_idx << 16) | (1000 + clip_num)` (contoh Clip 11 Frame 0 = `1011`).
   - Kirim chunk via `cmd=6` (`16,384` B/chunk), tidur `50 ms`, lalu `cmd=4`.
3. Kirim thumbnail `.mini` frame pertama lewat `cmd=3` (`file_type=2, slot=clip_num`) + `cmd=6` + `cmd=4`.
4. Set nama clip lewat `cmd=12` (`file_type=2, slot=clip_num`).

---

## Bab 10: Spesifikasi Format File Biner Switcher

### 1. Format `.pic` (10-bit YCbCr 4:2:2 Rec.709)
- **Header 20 Bytes (`<5I`):** `(version=1, standard_id, flags, 0, 0)`
  - `standard_id`: `0`/`1` = `1920x1080`, `2`/`3` = `1280x720`, `4` = `720x576`, `5` = `720x480`.
  - `flags`: `(1 << 16) | (has_alpha << 1)` (live Still #1 teramati `0x00010000`).
- **Payload 1080 (`5,529,600` bytes; total `5,529,620` B):**
  - Field-interlaced: `540` baris Field 0 (baris genap `0,2..1078`) disusul `540` baris Field 1 (baris ganjil `1,3..1079`).
  - Tiap baris = `1,280` `uint32_le` (`5,120` B), masing-masing menampung **3 sampel 10-bit** urutan UYVY (`[Cb0, Y0, Cr0, Y1, ...]`) dengan rumus: `word = s0 | (s1 << 10) | (s2 << 20)`.
- **Payload 720p (`3,686,400` bytes; total `3,686,420` B):**
  - Progressive `720` baris × `2,560` `uint16_le` (10-bit di LSB tiap word 16-bit).
- **Matriks Warna Rec.709 Eksak (`FUN_00437aa0`, `FUN_00437b10`):**
  - **Encode (`r,g,b` dalam `0..1`):** `Y = round((0.183r + 0.614g + 0.062b)*1024 + 0.5) + 64`; `Cb = round((-0.101r - 0.338g + 0.439b)*1024 + 0.5) + 512`; `Cr = round((0.439r - 0.399g - 0.040b)*1024 + 0.5) + 512`. Filter kroma horizontal: `(prev + 2*cur + next) >> 2`.
  - **Decode (`y = Y/1024 - 0.0625`, `cb = Cb/1024 - 0.5`, `cr = Cr/1024 - 0.5`):** `R = 1.164y + 1.793cr`; `G = 1.164y - 0.213cb - 0.534cr`; `B = 1.164y + 2.115cb`.
- **Alpha Tertanam (`flags & 2`, `FUN_00437d00`):** Bit 0 sampel kroma membawa penanda transisi alfa (`& 0xffe` untuk membersihkan LSB saat membawa alpha).

### 2. Format `.mini` (`20,736` Bytes / `0x5100`)
- Gambar mentah `96 × 54` piksel × `4` byte **BGRA/RGB32** (`[B, G, R, 0]`) tanpa header file terpisah.

### 3. Format `dv%03d.mem` (User Memory Snapshot, `cmd=13/14`)
Ter-verifikasi langsung pada file live `dv001.mem`, `dv002.mem`, dan `dv999.mem`:
- **Header 20 Bytes (`<5I`):** `(format_ver = 3, 0x00650008, 0x00010001, 1, fw_ver)`.
  - Contoh live: `dv001.mem` / `dv002.mem` memiliki `fw_ver = 0x01050006` (`1.5.0.6`, `606` pasang = `4,868` bytes); `dv999.mem` memiliki `fw_ver = 0x01070007` (`1.7.0.7`, `612` pasang = `4,916` bytes).
- **Body `N × 8` Bytes:** Array `(uint32_le full_cid, uint32_le value)` identik dengan isi paket RealTime DVIP. Bisa di-parse, dibandingkan antar slot, atau dimodifikasi per-control secara presisi.

### 4. Format `input_names.mem` (`cmd=18`)
Ter-verifikasi langsung dari `idx=0` (`input_names.mem`) dan `idx=1` (`input_names001.mem`):
- **Ukuran Total:** **`576` bytes** = `16` record fixed **`36` bytes** (`16 × 36 = 576`).
- **Layout Record 36-byte:**
  - `[0..4]`: `uint32_le byte_len` (panjang byte UTF-16LE, mis. `8` = 4 char `"Input 1"`, `10` = 5 char `"SDI Out"`).
  - `[4..24]`: Buffer `20` bytes UTF-16LE (`<= 10` unit, diakhiri `0x0000`; byte setelah NUL berisi residu memori).
  - `[24..36]`: Trailer tetap `12` bytes (`08 00 65 00 01 00 01 00 01 00 00 00`).

### 5. Struktur Direktori Storage Internal Switcher
- `/home/se1200/user_data/stills/` -> `still%03d.pic`, `still%03d.mini`, `still%03d.name`
- `/home/se1200/user_data/clips/` -> `clip%03d_%03d.pic`, `clip%03d.mini`, `clip%03d.name`, `clip%03d.info`
- `/home/se1200/user_data/mems/` -> `dv%03d.mem`, `dv%03d.name`, `system.mem`, `input_names.mem`, `input_names%03d.mem`, `network_init.sh`
- `/home/se1200/config/` -> `version`, `os_version`, `audio`
- `/home/se1200/software/` -> `current`, `v%d.%d.%d.%d/`

---

## Bab 11: Arsitektur Firmware (`merlin1_processor`, `merlin_streamer`) & Feature-Gating SE-650

### Deteksi Model di `merlin1_processor` (`0x063a68`)
Daemon membaca `/home/se1200/config/version` (`"%s %d.%d"`) saat startup dan memilih konfigurasi FPGA/MCU/menu:

| `major` | `minor` | Model Switcher | Bitstream FPGA | Firmware Panel MCU | Tabel Nama Default |
| :---: | :---: | :--- | :--- | :--- | :--- |
| `0` | `*` | **SE-1200** | `merlin_se1200_ic.bit` | - | `0x07d054` |
| `1` | `0` | **SE-700** | `merlin_se700_ic.bit` | `firmware_se700.bin` | `0x07d234` |
| `1` | `1` | **SE-650** | `merlin_se650_ic.bit` | `firmware_se650.bin` | `0x07d400` (`Input 1..4`, `Still 1..2`, `SDI Out`, `HDMI Out`) |
| `2` | `0` | **HS-1200** | `merlin_se1200_ic.bit` | `firmware_hs1200.bin` | - |
| `2` | `1` | **YE-100** | `merlin_se1200_ic.bit` | - | - |
| `2` | `2` | **YS-100** | `merlin_se1200_ic.bit` | - | - |
| `2` | `3` | **HS-1300** | `merlin_se1200_ic.bit` | - (punya `Recorder Command` `cmd=19`) | - |

### Modul RTTI `CDV_*_Ctrl` & Kesimpulan Feature-Gating SE-650
- **Kelas Kontrol Aktif (`CDV_*`):** `CDV_Audio_Ctrl`, `CDV_Chroma_Key_Ctrl`, `CDV_Clip_Ctrl`, `CDV_Dsk_Trans_Ctrl`, `CDV_File_Ctrl`, `CDV_Ftb_Ctrl`, `CDV_GPI_Out_Ctrl`, `CDV_HDMI_Out_Ctrl`, `CDV_Input_Ctrl`, `CDV_Keyer_Ctrl`, `CDV_Linear_Key_Ctrl`, `CDV_Mask_Ctrl`, `CDV_Matte`, `CDV_Me_Trans_Ctrl`, `CDV_Mem_Ctrl`, `CDV_Mix_Eff_Ctrl`, `CDV_Multi_Image_Ctrl`, `CDV_PinP_Ctrl`, `CDV_Proc_Amp_Ctrl`, `CDV_SDI_Out_Ctrl`, `CDV_Still_Ctrl`, `CDV_Switcher_Ctrl`, `CDV_System_Ctrl`, `CDV_Transition_Engine`, `CDV_Wipe_Ctrl`.
- **Kesimpulan Penting:** Engine DVIP **15-section tidak dipangkas** di software SE-650 (`612` kontrol tetap diekspos lewat TCP DVIP, termasuk `CDV_Proc_Amp_Ctrl`, `CDV_Keyer_Ctrl`, `CDV_Chroma_Key_Ctrl`, `CDV_PinP_Ctrl`). Batasan SE-650 dibanding SE-700/1200 berasal dari: **(1)** I/O FPGA `merlin_se650_ic.bit` (4 video input fisik: 2× SDI + 2× HDMI + 2 Still; 1× SDI Out + 1× HDMI Out; codec audio `adau1361`), **(2)** panel fisik MCU `firmware_se650.bin`, **(3)** pohon menu OSD (`CMenu_PinP`, `CMenu_PinP_Keyer`, `CMenu_DSK`), dan **(4)** tabel nama input `0x07d400`.

### Detail `merlin_streamer` (Streaming Video Live Internal)
- Berisi DWARF `.debug_macinfo` yang mengonfirmasi `#define MERLIN_CTRL_MAIN_VERSION 101`, `#define MERLIN_CTRL_SYSTEM_VERSION 7`, dan `DV_MAX_MEM_NUM/STILL_NUM/CLIP_NUM 999`.
- Dikendalikan lewat DVIP `S12:0x0002` (`streamSize`: `0`=Full, `1`=Half, `2`=Quarter, `3`=Sixth) + Command Port `cmd=15` (`1`=Start, `2`=Stop).
- Memanggil script `streamer_full.sh` / `streamer_resize.sh`: pipeline GStreamer 0.10 `mfw_v4lsrc ! vpuenc codec=12 ! tcpserversink host=192.168.1.100 port=5000` (MJPEG; *catatan: IP `192.168.1.100` ter-hardcode di script shell bawaan, sehingga port 5000 pada i.MX6 hanya bind ke alamat tersebut kecuali dikonfigurasi*).

---

## Bab 12: Audit Kode Web Remote Saat Ini & Roadmap Fase 2

Hasil audit kode terhadap [dvip_client.py](file:///D:/son/se650/web/dvip_client.py) dan [index.html](file:///D:/son/se650/web/templates/index.html) menemukan **7 bug Control ID / Enum** serta 1 mekanisme state machine yang perlu diperbaiki pada Fase 2:

| # | Fitur | Implementasi Saat Ini (Salah) | ID / Enum Resmi (Benar) | Lokasi |
| :---: | :--- | :--- | :--- | :--- |
| 1 | **Auto Save** | `0x00010010` | `S01:0x0012` (`0x00010012`) | `dvip_client.py:305`, `index.html:1581` |
| 2 | **BKG Bus Matte (HSL)** | `0x0002000e..0x00020010` *(Wipe Shade)* | `S02:0x0082..0x0084` (`busMatteHue/Sat/Luma`) | `dvip_client.py:224..226`, `index.html:2084..2086` |
| 3 | **Output HDMI1 & SDI1** | `0x0005000f` = SDI1, `0x00050010` = HDMI1 | `S05:0x000f` = `outputHdmiSelect`, `S05:0x0010` = `outputSDI1` | `dvip_client.py:285..286`, `index.html:1353..1357` |
| 4 | **HDMI Out 1080 Mode** | `0x00050014` *(gpioutSrc)* | `S05:0x0017` (`0x00050017`) | `dvip_client.py:288`, `index.html:1361` |
| 5 | **Multiview Flags** | `0x00050015..0x00050017` *(GPI Delay/Width/HDMI)* | `0x0005000a` (`AutoNum`), `0x0005000b` (`LabelInfo`), `0x00050009` (`TranspLabels`) | `dvip_client.py:289..291`, `index.html:1367..1369` |
| 6 | **Audio Source Enum** | `0` = Follow, `1` = External | `0` = `EXTERNAL`, `1` = `FOLLOW`, `2..9` = `INPUT1..8` | `index.html:1402..1403` |
| 7 | **HDMI1 vs SDI2 Audio Enable** | `0x00060005` = HDMI Audio, `0x00060006` = Audio Out | `0x00060004` = `SDI1`, `0x00060005` = `SDI2`, `0x00060006` = `HDMI1` | `dvip_client.py:298`, `index.html:1412..1413` |
| + | **DSK Auto & FTB State Machine** | Hanya toggle / tidak cek enable & `S07` | Cek `S02:0x52/0x53` + `S07:0x05`; FTB cek `S02:0x8c` + `S07:0x0a` | `dvip_client.py` & `app.py` |

### Roadmap Pengembangan Fase 2
1. **Hotfix Kompatibilitas Protokol:** Perbaiki 7 bug Control ID / Enum di atas serta tambahkan endpoint state machine `DSK Auto/Cut` (`S07:0x05`) & `FTB` (`S07:0x0a`).
2. **Kalibrasi ProcAmp Individual per Input (`S03:0x00X0..X6`):** Kontrol presisi `BlackLevel`, `ChromaGain`, `WhiteClip`, `FreezeMode`, `FrameMode` untuk Input 1–4, plus tombol Lock/Preset & **10-bit Waveform / Vectorscope** berbasis `.pic` decoder (`pic_codec.py`).
3. **Chroma Keyer Auto (`cmd=20`) & OSD Menu Remote (`cmd=21`):** Auto color sampling satu klik dan navigasi menu OSD langsung dari web UI.
4. **Clip / Stinger Manager (`S13`, `S14`):** Upload & kelola sequence `.pic` multi-frame dengan `slot_arg = (frame<<16)|(1000+clip)`.
5. **Input Names Editor (`cmd=18`) & `.mem` User Memory Diff/Editor:** Edit label 16 sumber secara visual (`576` B UTF-16LE) dan inspeksi/edit snapshot `.mem` (`20B` header + `N×8B` pairs) serta tombol `Save System Memory` (`S08:0x0000=1000`).
6. **UDP Auto-Discovery (`5002`):** Pemindaian otomatis SE-650 di LAN lewat socket pengirim UDP yang menerima balasan broadcast `47` byte.

