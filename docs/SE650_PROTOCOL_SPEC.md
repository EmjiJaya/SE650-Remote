# Datavideo SE-650 Protocol & Architecture Specification

Dokumen ini merangkum hasil reverse engineering terhadap firmware dan utilitas PC Datavideo SE-650 di `D:\son\se650\` untuk kebutuhan rekreasi aplikasi `SwitcherImageImEx` dengan fitur **remote hardware SE-650** penuh (tidak hanya transfer gambar/still).

## 1. Arsitektur & Komponen yang Dianalisis

1. **Switcher Hardware (Embedded Linux / i.MX6)** — `D:\son\se650\se650 se700 usb v1.7.0.7\Datavideo\software\se700mu\`
   - `merlin1_processor` (452 KB, ARM 32-bit ELF): daemon kontrol utama switcher (`RealTimePanelComms`, `PanelCommandComms`, `PanelControlComms`, serta modul `CDV_*_Ctrl`).
   - `merlin_streamer` (59 KB, ARM 32-bit ELF) & `merlin_init.sh`: layanan streaming dan inisialisasi sistem.
   - `t1-se650.pyc` (6,905 bytes, Python 2.5 bytecode magic `62061`): layanan UDP discovery (`ipfinder_svr V0.5`, `HOSTNAME = "SE-650__"`).
   - `firmware_se650.bin` & `merlin_se650_ic.bit`: firmware MCU panel dan bitstream FPGA SE-650.
2. **PC Client (`SwitcherImageImEx_v0.9.7.6.exe`)** — diekstrak dari `D:\son\se650\SwitcherImageImEx_v0.9.7.6\SwitcherImageImEx_v0.9.7.6.zip`
   - Qt5 / QML MinGW 32-bit x86 PE (`Qt5Core.dll`, `Qt5Gui.dll`, `Qt5Network.dll`, `Qt5Qml.dll`, `Qt5Quick.dll`).
   - Dibangun di atas codebase penuh kontrol switcher Datavideo (`DVIP` + `Machine` C++ object + QML pages untuk `keyer`, `chroma`, `mask`, `matte`, `pinp`, `audio`, `wipe`, `stills`, `clips`, `ftbPanel`, `panelTransitionPanel`, dll.).

---

## 2. Protokol UDP Discovery (`t1-se650.pyc` & `FUN_00439490`)

- **Transport & Cara Kerja (`t1-se650.pyc`, `6,905` bytes, Python 2.6 magic `6df20d0a`, `ipfinder_svr V0.5`):**
  - Listener bind `('', 5002)`, mengambil port pengirim `UDP_DST_PORT = remote_ip[1]`, menutup socket listener, lalu mengirim balasan melalui `dvipRtn(rtnData)` yang bind `(localIP, 5002)` -> **`sendto(rtnData, ('<broadcast>', UDP_DST_PORT))`** (client harus menerima reply pada socket pengirim di subnet yang sama agar broadcast reply sampai).
- **Konstanta (`t1-se650.pyc`):**
  - `UDP_SRC_PORT = 5002` (`0x138a`)
  - `BROADCAST_TYPECODE = 128` (`0x80`), `UDP_TYPECODE = 129` (`0x81`, hanya log `'UDP TYPECODE'`)
  - `HOSTNAME = "SE-650__"`, `ACK = 6`, `NACK = 21`
- **Command Dispatch yang Diimplementasikan di `t1-se650.pyc`:**
  - `CMD 0` (`ETH_REQ`): request `>H2B7s` `(11, 128, 0, b'ETH_REQ')` -> balas **47 bytes (`0x2f`)** `>h2BB15sB6B4B4B4B4B4B`:
    `(47, 128, 0, dhcp_flag, "SE-650__<oktet_terakhir_ip>" zero-padded 15B, 0, mac[6], ip[4], netmask[4], gateway[4], 8,8,8,8, 168,95,1,1)` (`dhcp_flag` diparsing dari `/etc/rc.d/rc.conf` cek `IPADDR0` & `DHCP`; DNS hardcoded `8.8.8.8` & `168.95.1.1`).
  - `CMD 1` (`FWVER_REQ`): balas 5 bytes `>H3B` `(5, 128, 1, 6)` (stub ACK).
  - `CMD 6` (`E2P_DEFAULT`): request `>H2B6B11s` `(21, 128, 6, mac[6], b'E2P_DEFAULT')` -> cek 6 byte MAC match -> balas 5 bytes `>H3B` `(5, 128, 6, 6)` (stub ACK).
- **Konstanta Tanpa Handler di `t1-se650.pyc` (`BROADCAST_CMD_02..05`):**
  - `CMD 2` (`SET_DHCPMODE`, `12s`), `CMD 3` (`SET_IPADR`, `9s`), `CMD 4` (`RESET`, `5s`), `CMD 5` (`BOOTLOADER`, `10s`) didefinisikan sebagai konstanta saja namun tidak didispatch pada daemon `t1-se650.pyc` (konfigurasi IP/DHCP switcher dilakukan lewat RealTime DVIP `S01:0x0006..0x0009`).

---

## 3. TCP Channel Allocation & Koneksi (`FUN_00404ca0`, `FUN_00405280`, `FUN_004064a0`)

Sebelum membuka koneksi kontrol dan command, client melakukan negosiasi channel ke switcher:

1. **Channel Allocation Handshake**
   - Buka koneksi **TCP** ke **port `5009` (`0x1391`)**.
   - Kirim paket **8 bytes** (Little-Endian `uint32`):
     ```text
     [uint32_le length = 8] [uint32_le magic = 0x55AA0001]
     ```
     Byte raw: `08 00 00 00 01 00 AA 55`
   - Terima balasan **8 bytes**:
     ```text
     [uint32_le length = 8] [uint32_le payload]
     ```
     Validasi `(payload >> 16) == 0xAA55`. Port kanal real-time yang dialokasikan adalah:
     ```text
     real_time_port = payload & 0xFFFF
     ```
2. **Dual TCP Connections**
   - **RealTime Socket (`RealTimePanelComms`):** connect TCP ke `real_time_port` (validasi `>= 5000`).
   - **Command Socket (`PanelCommandComms`):** connect TCP ke `command_port = real_time_port + 1`.

---

## 4. RealTime DVIP Control Protocol (`FUN_00404380`, `FUN_00404290`, `FUN_00404970`, `FUN_00408410`)

Digunakan untuk sinkronisasi status panel & kontrol hardware real-time (PGM/PVW, CUT, AUTO, T-Bar, Keyer, DSK, FTB, Audio, dll.).

### Framing Paket TCP
Semua paket TCP di `RealTime` dan `Command` diawali `uint32_le total_length` (termasuk 4 byte field length itu sendiri):

```text
+------------------+------------------+-----------------------------------+
| uint32_le length | uint32_le flags  | Pasangan (control_id, value) ...  |
| (min 8 bytes)    | (header / 0)     | masing-masing 8 bytes (2x uint32) |
+------------------+------------------+-----------------------------------+
```

- Setiap item kontrol berukuran **8 bytes**:
  - `uint32_le full_control_id = (section_id << 16) | control_id`
  - `uint32_le value`
- Saat paket masuk dari switcher (`FUN_00404290`), jumlah pasangan dihitung dari `length >> 3` (dikurangi header 8 byte).
- Saat client mengirim perubahan (`FUN_00404970`), client mengirim array pasangan `(full_control_id, value)` untuk kontrol yang berubah.

### Section IDs (`FUN_00408410`)
`section_id = full_control_id >> 16` mendukung **15 section (`0x0` .. `0xE`)**:
- Section `0x0`: max 41 kontrol (`< 0x29`)
- Section `0x1`: max 21 kontrol (`< 0x15`)
- Section `0x2`: max 190 kontrol (`< 0xbe`)
- Section `0x3`: sub-indexed `(ctrl >> 4) * 0x5c`, sub-ctrl `< 10`
- Section `0x4`: max 3 kontrol
- Section `0x5`: max 25 kontrol (`< 0x19`)
- Section `0x6`: max 8 kontrol
- Section `0x7`: max 15 kontrol (`< 0xf`)
- Section `0x8`: max 17 kontrol (`< 0x11`)
- Section `0x9`: 32-entry bit/index (`& 0x1f`)
- Section `0xA`: max 6 kontrol
- Section `0xB`: 32-entry bit/index (`& 0x1f`)
- Section `0xC`: max 3 kontrol
- Section `0xD`: max 7 kontrol
- Section `0xE`: 32-entry bit/index (`& 0x1f`)

### Fitur Remote Hardware yang Tersedia di `SwitcherImageImEx` (`Machine` C++ / QML)
Class `Machine` dan QML UI yang ter-compile di dalam executable sudah memiliki binding untuk:
- **Bus Selection:** `on_PGM01_clicked`..`06`, `on_PGMBKG_clicked`, `on_PGMBLK_clicked`, `on_PVW01_clicked`..`06`, `on_PVWBKG_clicked`, `on_PVWBLK_clicked`, `DV_SRC_BLACK`, `DV_SRC_INPUT_01..16`, `DV_SRC_MATTE`, `DV_SRC_PATTERN`, `DV_SRC_PINP`, `DV_SRC_STILL1`, `DV_SRC_PGM`, `DV_SRC_PVW`, `DV_SRC_PGM_DSK1`, `DV_SRC_PVW_DSK1`, `DV_SRC_PGM_CLEAN`, `DV_SRC_PVW_CLEAN`, `DV_SRC_MULTIVIEW`
- **Transition:** `transitionCutSend()`, `transitionAutoSend()`, `tBarValueSend()`, `transitionControlCommandSend()` (`TRANSITION_CONTROL_MIX`, `WIPE`, `CLIP`, `BACKGROUND`, `KEY_0_PGM`, `KEY_1_PGM`, `KEY_0_PVW`, `KEY_1_PVW`, `PRIORITY`, `TRANS_PVW`, `REVERSE`, `NORMAL_REVERSE`)
- **FTB:** `ftbCommandSend()` (`FTB_ENABLE`, `FTB_FTB`)
- **DSK & Delegate Bus:** `dskTransitionCommandSend()` (`DSK_TRANSITION_DSK_0_PGM`, `DSK_1_PGM`, `DSK_0_PVW`, `DSK_1_PVW`, `CUT`, `AUTO_TRANS`), `delegateBusCommandSend()` (`DSK_0_BUS_DELEGATE`, `DSK_1_BUS_DELEGATE`)
- **Keyer / Chroma / PinP / Matte:** `keyerControlCommandSend()` (`KEYER_CONTROL_ON`, `LIN`, `LUMA`, `CHROMA`, `MATTE`, `TOP`, `SELF`, `SPLIT`, `PINP`, `PINP_LITE`), `doChromaKeyerAuto()`, `startChromaKeyerAuto()`, parameter matte/chroma
- **Audio:** `DV_AUDIO_MODE_{OFF,DIGITAL,ANALOG}`, `DV_AUDIO_SOURCE_{EXTERNAL,FOLLOW,INPUT1..8}`, `DV_AUDIO_ANALOG_LEVEL_{AUTO,SMPTE,EBU}`, `SDI1AudioEnable`, `SDI2AudioEnable`, `HDMI1AudioEnable`

---

## 5. Command Port & Transfer Gambar (`rt_port + 1`)

### Framing (`FUN_00405c00`, `FUN_00405c60`, `FUN_00429d30`)
```text
+------------------+------------------+-----------------------------------+
| uint32_le length | uint32_le cmd_id | Payload / argumen uint32_le & raw |
+------------------+------------------+-----------------------------------+
```

### Tabel Command IDs Lengkap (Ter-verifikasi via Ghidra, `merlin1_processor` Jump Table `0..21` @ `0x0322c0`, & Live `10.10.10.92:5004`)
| Command ID | Nama / Operasi | Request Payload (`uint32_le` kecuali disebut) | Balasan / Catatan |
| :--- | :--- | :--- | :--- |
| `0`, `1` | **Internal Status / Sync** (`0x33ed4`, `0x33e74`) | Internal | Handler internal status/ping |
| `2` (`0x02`) | **Open Still / Clip Frame** (`FUN_0042ab40`, `FUN_0042adb0`) | `[slot, mode]` (`0`=Read, `1`=Write) | `[8+? , ok]` -> lanjut `cmd=5` (read) atau `cmd=6` (write) |
| `3` (`0x03`) | **Open Mini-Pic Write** (`FUN_0042a6b0`) | `[file_type, slot, 1]` (`1`=Still, `2`=Clip) | Lanjut `cmd=6` (max chunk `4000` bytes) + `cmd=4` |
| `4` (`0x04`) | **Close / Commit File** | *(tanpa argumen, `length=8`)* | Wajib menunggu `50 ms` (`msleep(50)`) sebelum `cmd=4` setelah write Still |
| `5` (`0x05`) | **Read Chunk** | `[req_bytes]` (umumnya `4000`) | `[len, ok, chunk_size, ...raw_bytes]`; loop sampai `chunk_size <= 0` |
| `6` (`0x06`) | **Write Chunk** | `[chunk_size, chunk_index, ...raw_bytes]` | Max `0x4000` (`16384`) bytes untuk Still, `4000` bytes untuk Mini/Names; ack `resp[8:12] == chunk_index` |
| `7` (`0x07`) | **No-Op** (`0x327f8`) | - | Handler kosong |
| `8` (`0x08`) | **Read Mini-Pic** (`FUN_0042a4f0`) | `[file_type, slot]` (`1`=Still, `2`=Clip) | Reply single packet `length = 0x510c` (`20748`), raw `20736` (`0x5100`) bytes di offset `12` |
| `9`, `10` | **Internal Aux** (`0x45ac0`, `0x4593c`) | Internal | Fungsi bantu internal |
| `11` (`0x0b`) | **Get Name** (`FUN_0042dce0`) | `[file_type, slot]` (`0`=UserMem, `1`=Still, `2`=Clip) | Byte offset `8` = `char_count`, offset `12..` = string UTF-16LE |
| `12` (`0x0c`) | **Set Name** (`FUN_0042d880`) | `[file_type, slot, char_count (max 12), ...utf16le]` | String dipad hingga kelipatan 4 bytes |
| `13` (`0x0d`) | **Get User Memory `.mem`** (`FUN_0042a350`) | `[slot]` | Reply `[len, ok, ...raw_bytes]` (`20B header + N×8B pairs`; live slot #1 = `4,868` bytes, slot #999 = `4,916` bytes) |
| `14` (`0x0e`) | **Store User Memory `.mem`** (`FUN_0042a430`) | `[slot, ...raw_bytes]` | Menulis file `dv%03d.mem` |
| `15` (`0x0f`) | **Stream Control** (`FUN_0042cb00`, `FUN_0042cbc0`) | `[action, 0]` (`1`=Start, `2`=Stop) | Kontrol streaming output (`merlin_streamer`) |
| `16` (`0x10`) | **Store Software / Upgrade File** (`FUN_0042bdb0`) | Chunked firmware upload | Menulis ke `/home/se1200/software/v%d.%d.%d.%d/%s` |
| `17` (`0x11`) | **Install Software Upgrade** (`FUN_0042c7a0`) | `[ver_num]` | Memicu instalasi paket upgrade |
| `18` (`0x12`) | **Get / Store Input Names** (`FUN_0042b7c0`, `FUN_0042ba60`) | `[idx, mode]` (`0`=Read, `1`=Write) | `idx=0` = `input_names.mem`, `idx>0` = `input_names%03d.mem`; lanjut `cmd=5`/`cmd=6` + `cmd=4` |
| `19` (`0x13`) | **Recorder Command** (`0x33838` -> `0x4edf0`/`0x4ed0c`) | `[rec_cmd]` | `Recorder Command: %d` (khusus HS-1300 built-in SD recorder) |
| `20` (`0x14`) | **Chroma Keyer Auto** (`0x42cc80` -> `0x3392c` -> `0x32168`) | `[keyer_idx]` (`0`=Key 1 bila `delegateBus==2`, else `1`=Key 2) | Paket `[12, 20, keyer_idx]`; jalankan `chroma_keyer_auto_setup`; client refresh setelah `1800 ms` (`0x708 ms`) |
| `21` (`0x15`) | **Send OSD Menu Command** (`0x3396c` -> `0x321e8`) | `[menu_cmd]` | `send menu command: %d`, mengirim perintah langsung ke handler menu OSD `0x0442bc` |

### Format Biner `.pic` & `.mini` (Ter-verifikasi Ghidra & Live Still #1 = `5,529,620` bytes)
- **Header `.pic` (20 bytes = `<5I` Little-Endian):**
  `(version = 1, standard_id, flags, 0, 0)`
  - `standard_id`: `0`/`1` = 1080 (`1920 × 1080`), `2`/`3` = 720p (`1280 × 720`), `4` = 576i (`720 × 576`), `5` = 480i (`720 × 480`).
  - `flags`: `(1 << 16) | (has_alpha << 1)` (live non-alpha Still #1 teramati `(1, 0, 0x00010000, 0, 0)`).
- **Payload 1080 (`1920 × 1080`, `5,529,600` bytes = `1080 × 5120` bytes, total file `5,529,620` bytes):**
  - **Field-interlaced:** `540` baris pertama = Field 0 (scanlines genap `0, 2, ..., 1078`); `540` baris berikutnya = Field 1 (scanlines ganjil `1, 3, ..., 1079`).
  - **Packing 10-bit UYVY (`FUN_00436090` / `FUN_00437550`):** Tiap baris memiliki `3840` sampel 10-bit (`1920 × 2`) berurutan `[Cb0, Y0, Cr0, Y1, ...]`, dipaket **3 sampel per `uint32_le`** (`1280` word = `5120` bytes/baris):
    `word = s0 | (s1 << 10) | (s2 << 20)`.
- **Payload 720p (`1280 × 720`, `3,686,400` bytes = `720 × 5120` bytes, total file `3,686,420` bytes):**
  - Progressive `720` baris × `2560` `uint16_le` (`1280 × 2` UYVY, 10-bit di LSB).
- **Matriks Warna Rec.709 Eksak (`FUN_00437aa0` & `FUN_00437b10`):**
  - **Encode (`r, g, b` ∈ `0..1`):**
    - `Y  = round((0.183*r + 0.614*g + 0.062*b)*1024 + 0.5) + 64`
    - `Cb = round((-0.101*r - 0.338*g + 0.439*b)*1024 + 0.5) + 512`
    - `Cr = round((0.439*r - 0.399*g - 0.040*b)*1024 + 0.5) + 512`
    - Filter kroma horizontal 4:2:2 pada piksel genap: `(prev + 2*cur + next) >> 2`.
  - **Decode (`y = Y/1024 - 0.0625`, `cb = Cb/1024 - 0.5`, `cr = Cr/1024 - 0.5`):**
    - `R = 1.164*y + 1.793*cr`
    - `G = 1.164*y - 0.213*cb - 0.534*cr`
    - `B = 1.164*y + 2.115*cb`
  - **Alpha Tertanam (`flags & 2`, `FUN_00437d00`):** Bit 0 pada sampel kroma menandai transisi alfa; bit 0 pada kroma dibersihkan (`& 0xffe`) saat nilai alfa ditransmisikan.
- **Thumbnail `.mini` (`20,736` / `0x5100` bytes):** `96 × 54` piksel × 4 bytes BGRA/RGB32 (`[B, G, R, 0]`).
- **Path Storage di Switcher (`merlin1_processor`):**
  - Stills: `/home/se1200/user_data/stills/still%03d.pic`, `.mini`, `.name`
  - Clips: `/home/se1200/user_data/clips/clip%03d_%03d.pic`, `.mini`, `.name`, `.info`
  - User Memories: `/home/se1200/user_data/mems/dv%03d.mem`, `dv%03d.name`, `system.mem`, `input_names.mem`

### Section DVIP untuk Stills, User Memory & Clips (`S08..S0E`, Ter-verifikasi Live)
- **Section `0x08` (User Memory Action):** `S08:0x0000` = slot (`1..99`, `1000`=SystemMem, `0xFFFFFFFF`=FactoryDefault), `S08:0x0003` = action (`1`=Load/Recall, `2`=Store, `3`=Delete).
- **Section `0x09` (`S09:0x0000..0x001f`):** Bitmask 32× `uint32` slot User Memory yang terisi (live: `[1, 2, 999]`).
- **Section `0x0A` (Still Action):** `S10:0x0000` = slot (`1..999`), `S10:0x0001` = Source Buffer (`0..8`), `S10:0x0002` = action (`1`=Load, `2`=Save, `3`=Grab, `4`=Delete).
- **Section `0x0B` (`S11:0x0000..0x001f`):** Bitmask 32× `uint32` slot Still yang terisi (live: 56 slot aktif).
- **Section `0x0E` (`S14:0x0000..0x001f`):** Bitmask 32× `uint32` slot Clip yang terisi (live: `[11..19]`).

---

## 6. Live-Verified SE-650 DVIP Control ID Map (`10.10.10.92`, FW `1.7.0.7`)

Hasil capture langsung dari hardware SE-650 (`dvip_monitor.py`, `dvip_initial_state.json`, dan `dvip_events.log`):

### Initial Sync & Keepalive
- **Allocator (`TCP 5009`):** mengalokasikan `real_time_port = 5001` dan `command_port = 5002`.
- **Initial Sync:** mengirim **612 kontrol** dalam 2 paket beruntun (`499` + `113` pasangan `(cid, val)`) mencakup Section `0..14`.
- **Keepalive / ACK:** setelah setiap paket masuk pada `real_time_port`, client membalas `08 00 00 00 00 00 00 00` (`[uint32_le 8, uint32_le 0]`).

### System Info (Section `0x00`)
| Control ID | Full ID | Keterangan | Nilai Teramati |
| :--- | :--- | :--- | :--- |
| `S00:0x0002` | `0x00000002` | `MERLIN_CTRL_MAIN_VERSION` | `101` |
| `S00:0x0003` | `0x00000003` | Firmware Version (`uint32` packed) | `0x01070007` (`1.7.0.7`) |
| `S00:0x0009` | `0x00000009` | `MERLIN_CTRL_SYSTEM_VERSION` | `7` |

### Live Tally & Transition State (Section `0x00`)
| Control ID | Full ID | Keterangan | Nilai / Bitmask |
| :--- | :--- | :--- | :--- |
| `S00:0x000a`..`0x000e` | `0x0000000a`..`0x0000000e` | Tally Input 1..5 | `0` = Off, `1` (`0x1`) = PVW (Hijau), `4` (`0x4`) = PGM (Merah), `5` (`0x5`) = PGM+PVW, `6` = Aktif saat transisi |
| `S00:0x001f` | `0x0000001f` | Transition Active State | `1` = Idle, `2` = Transitioning |

### Bus Selection, Transition & Keyer/DSK (Section `0x02` & `0x07`)
| Control ID | Full ID | Keterangan | Nilai / Tipe Data |
| :--- | :--- | :--- | :--- |
| `S02:0x0056` | `0x00020056` | **PGM Bus Source** | `uint32`: `0`=BKG, `1`=In1, `2`=In2, `3`=In3, `4`=In4, `5`=STILL |
| `S02:0x0057` | `0x00020057` | **PVW Bus Source** | `uint32`: `0`=BKG, `1`=In1, `2`=In2, `3`=In3, `4`=In4, `5`=STILL |
| `S02:0x0058` | `0x00020058` | **Transition Type** | `uint32`: `0`=Mix, `1`=Wipe (SE-650 tidak memiliki tombol `CLIP`, `DSK AUTO`, atau `FTB` — fitur tersebut milik SE-700/SE-1200) |
| `S02:0x004f` | `0x0002004f` | **TRANS BG** | `uint32`: `0` / `1` |
| `S02:0x0000` | `0x00020000` | **Wipe Pattern** | `uint32`: `1`=Horizontal, `2`=Vertical |
| `S02:0x0054` | `0x00020054` | **Wipe REV** | `uint32`: `0` / `1` |
| `S02:0x0001` | `0x00020001` | **T-Bar / Transition Position** | `float32` IEEE-754 (`0.0` .. `100.0`; `CUT` memicu pulsa `0.0 -> 100.0 -> 0.0`) |
| `S07:0x0000` | `0x00070000` | **M/E Transition Action Trigger** | `uint32` (`1` memicu AUTO, `S07:0x0002` menjadi `2` lalu `3` lalu `0`; rate di `S07:0x0003` = `29`) |
| `S02:0x0050` / `S02:0x0013` | `0x00020050` / `0x00020013` | **Keyer PVW** | `0` / `1` (lamp feedback `S00:0x0021`: `0 <-> 3`) |
| `S02:0x0051` / `S02:0x0031` | `0x00020051` / `0x00020031` | **PiP PVW** | `0` / `1` (lamp feedback `S00:0x0023`: `0 <-> 3`) |
| `S02:0x005b` | `0x0002005b` | **Logo On/Off** | `0` / `1` (lamp feedback `S00:0x0024` & `S00:0x0025`: `0 <-> 3`) |
| `S08:0x0000` / `S08:0x0003` | `0x00080000` / `0x00080003` | **User Memory** | `S08:0x0000` = slot `1..3`, `S08:0x0003` = recall trigger (`1`) |

### Per-Input Proc Amp & Remapping (Section `0x03`)
Format ID: `ctrl = (input_0based << 4) | sub`, dengan `input_0based = 0..3` untuk Input 1..4 (terverifikasi dari `sub=7` remapping = `1, 2, 3, 4`):
| Sub-Control | Control ID (`X = 0..3`) | Keterangan | Tipe & Nilai Default |
| :--- | :--- | :--- | :--- |
| `sub = 0` | `S03:0x00X0` | **Black Level** | `float32` IEEE-754, default `0.0` |
| `sub = 1` | `S03:0x00X1` | **Chroma Gain** | `float32` IEEE-754, default `1.0` |
| `sub = 2` | `S03:0x00X2` | **White Clip** | `float32` IEEE-754, default `100.0` (teramati `91.0` di Input 3 & `90.0` di Input 4 pada snapshot awal) |
| `sub = 7` | `S03:0x00X7` | **Input Remapping** | `uint32`, default `1..6` |

### Verifikasi Tulis Balik (`TX`) Live (`dvip_ctl.py` ke `10.10.10.92`)
- **PVW & PGM Bus (`0x00020057`, `0x00020056`):** Terverifikasi langsung (`pvw 2` mengupdate tally `S00:0x000b` menjadi `5` / `PVW+PGM`, lalu dikembalikan ke `5`).
- **AUTO Transition (`0x00070000 = 1`):** Terverifikasi memicu transisi penuh (`T-Bar` `0.00 -> 100.00 -> 0.00`) dan menukar `PGM`/`PVW` (`PGM=2 | PVW=5`), lalu dikembalikan ke `5/5`.
- **Per-Input Proc Amp (`0x00030002`):** Terverifikasi menulis `float32(95.0)` ke Input 1 `White Clip`, bertahan saat dicek ulang dari koneksi baru, lalu dikembalikan ke `100.0`.

---

## 7. Observasi Live Command Port & Unknowns Tersisa
- **Live Command Port `10.10.10.92` (`5004` via allocator `5009`):**
  - `Still #1 .mini`: `20736` bytes (`96×54×4` RGB32), paket balasan `20748` (`0x510c`) bytes.
  - `Still #1 .pic`: `5,529,620` bytes dalam `1383` chunk (`cmd=5`), header `(1, 0, 0x00010000, 0, 0)`.
  - `UserMem #1`: `4,868` bytes (`cmd=13`).
- **Belum Diverifikasi Write/Trigger Langsung (tersedia lewat Flask & `dvip_ctl.py`):**
  - Verifikasi visual upload Clip penuh (`clip%03d_%03d.pic`) dan firmware upgrade (`cmd=16/17`).

---

## 8. Deep Reverse Engineering Findings (`SwitcherImageImEx_v0.9.7.6.exe` + FW `1.7.0.7`)

Hasil emulasi static table initializer `0x45b850..0x45c699`, traversal penuh pohon konstruktor wrapper (`0x40a680` -> `520` entri wrapper / `518` field raw), serta ekstraksi seluruh `128` properti dan `11` enum dari `machineControlObject` (`0x461c3c`) telah digabungkan dengan capture hardware live `10.10.10.92` (`dvip_initial_state.json`) ke dalam file referensi lengkap:

- **Peta Lengkap Control ID (Machine-Readable):** [dvip_control_map.json](file:///D:/son/se650/dvip_control_map.json) — mencakup `346` entri tabel statis (`S00`..`S08`, `S10`, `S12`, `S13`), ekspansi `160` kontrol `S03`, serta `3` section bitmask (`S09`, `S11`, `S14` × 32 entri) = **15 section DVIP**, cocok dengan `612` kontrol live SE-650.

### Enum Resmi (`machineControlObject`, `0x461c3c`)
- **`StandardHDEnum` (`S01:0x0000`):** `0=1080i60`, `1=1080i59.94`, `2=1080i50`, `3=720p60`, `4=720p59.94`, `5=720p50`.
- **`DV_Audio_SourceEnum` (`S06:0x0000`):** `0=EXTERNAL`, `1=FOLLOW`, `2..9=INPUT1..8`.
- **`DV_AudioModeEnum` (`S06:0x0002`):** `0=OFF`, `1=DIGITAL`, `2=ANALOG`.
- **`DV_Audio_Analog_LevelEnum` (`S06:0x0003`):** `0=AUTO`, `1=SMPTE`, `2=EBU`.
- **`Dv_src_select_Enum` (`0..27`):** `0=BLACK`, `1..16=INPUT_01..16`, `17=MATTE`, `18=PATTERN`, `19=PINP`, `20=STILL1`, `21=PGM`, `22=PVW`, `23=PGM_DSK1`, `24=PVW_DSK1`, `25=PGM_CLEAN`, `26=PVW_CLEAN`, `27=MULTIVIEW`.

### Control ID Kritis & State Machine yang Ter-verifikasi
| Section / ID | Properti / Fungsi | Tipe & Rentang | Keterangan Hasil Decompilasi |
| :--- | :--- | :--- | :--- |
| `S00:0x0003` / `0x04` / `0x28` | `pcUnitSoftwareVersion`, `pcUnitFPGAVersion`, `freeSpaceInfo` | `uint32` | Versi SW (`0x01070007`), FPGA, dan sisa ruang flash (`[0..9999999]`, live `665`) |
| `S01:0x0006..0x0009` | `useStaticIP`, `ipAddr`, `netMask`, `gateway` | `uint32` | Konfigurasi IP statis/DHCP switcher |
| `S01:0x0012` | `autoSave` | `uint32` `[0..1]` | **Auto Save** (bukan `S01:0x0010`) |
| `S02:0x000e..0x0012` | `wipeShadeHue/Sat/Luma/Soft/Pos` | `float32` | Warna & posisi **Wipe Shade**, bukan BKG Matte |
| `S02:0x0013..0x0081` | `Key1`, `Key2`, `DSK1`, `DSK2` | `uint` / `float` | `0x13`=Key1 Linear/On/Op, `0x1d..0x1f`=Matte HSL, `0x2b..0x30`=Mask; `0x31..0x4e`=Key2; `0x5b..0x6c`=DSK1; `0x6d..0x7e`=DSK2 |
| `S02:0x0082..0x0084` | `busMatteHue`, `busMatteSat`, `busMatteLuma` | `float32` (`0..360`, `0..100`) | **BKG Bus Matte** yang sebenarnya |
| `S02:0x008e..0x00a5` | `PiP1` (`DVE 1`, base `0xe64`) | `float32` / `uint` | `0x8e..0x95`=X/Y/Z (`0x95`=Z `0..16`), `0x96..0x9a`=Crop Size/L/R/T/B, `0x9c`=BorderSize, `0xa3..0xa5`=Border HSL |
| `S02:0x00a6..0x00bd` | `PiP2 / PiP Lite` (`DVE 2`, base `0x1044`) | `float32` / `uint` | `0xa7`=X, `0xad`=Z, `0xae..0xb2`=Crop, `0xb4`=BorderSize, `0xbb..0xbd`=Border HSL |
| `S03:0x00X0..0x00X7` | Per-Input (`X = 0..5`) | `float` / `uint` | `sub=0` BlackLevel (`0..100`), `1` ChromaGain (`0..16`), `2` WhiteClip (`0..100`), `5` FreezeMode (`0..3`), `6` FrameMode (`0..2`), `7` `inputsRemapping` (`0..16`) |
| `S04:0x0002` | `bEnableRemapping` | `uint32` `[0..1]` | Master enable untuk Crosspoint Input Remapping |
| `S05:0x0004..0x000b` | Multiview Layout & Flags | `uint32` | `0x04`=MV Mode (`0..5`), `0x05/06`=Main1/Main2 (`0..24`), `0x09`=Transp Labels, `0x0a`=AutoNum, `0x0b`=LabelInfo |
| `S05:0x000f..0x0018` | Output Routing, GPI & Tally | `uint32` | `0x0f`=HDMI (`0..27`), `0x10`=SDI1, `0x11`=SDI2, `0x12..0x16`=GPI Out (En/Mode/Src/Delay/Width), `0x17`=hdmiOut1080Mode, `0x18`=tallyMode |
| `S06:0x0004..0x0006` | Embedded Audio Enable | `uint32` `[0..1]` | `0x04`=SDI1AudioEnable, `0x05`=SDI2AudioEnable, `0x06`=HDMI1AudioEnable |
| `S07:0x0000..0x000e` | 3 Transition Engines (`ME / DSK / FTB`) | `uint32` | 3 blok identik (`0x00..0x04` M/E, `0x05..0x09` DSK, `0x0a..0x0e` FTB): `[+0]` action (`0`=AutoDone/Idle->`1`=Run, `5`=Cut), `[+2]` state (`2`=Running), `[+3]` duration (`me/dsk/ftbDuration` `0..9999`), `[+4]` flag |
| `S08:0x0000..0x0003` | User Memory & System/Default | `uint32` | `0x00`=slot (`1..999`, `1000`=SaveSystemMem di `FUN_00425ce0`, `0xFFFFFFFF`=FactoryDefault di `FUN_00425be0`) |
| `S12:0x0000..0x0002` | `merlin_streamer` Control | `uint32` | `0x02`=`streamSize` (`0`=Full, `1`=Half, `2`=Quarter, `3`=Sixth); berjalan via Command `0x0f` (`1`=Start, `2`=Stop) menggunakan `mfw_v4lsrc ! vpuenc codec=12 (MJPEG) ! tcpserversink host=192.168.1.100 port=5000` |
| `S13:0x0000..0x0006` | Clip Control | `uint32` | `0x00`=`clipSelect` (`0..999`), `0x02`=action (`3`=Delete di `FUN_0041ff20`), `0x06`=packed `(totalclipFrames << 16) | curclipFrame` |

### Protokol Upload Clip / Stinger (`FUN_0041ff20` / `doClipsTransport`)
1. Set `S13:0x0002 = 3` (hapus clip lama di slot tujuan), polling sampai nilainya kembali `0`.
2. Untuk setiap frame `.pic` (`frame_idx = 0, 1, ...`): kirim lewat **Command Port `cmd = 2`** (`Open Still Write` + `cmd = 6` + `msleep(50)` + `cmd = 4`) dengan **slot ter-encode**:
   `slot_arg = (frame_idx << 16) | (1000 + clip_num)` (contoh Clip 11 Frame 0 = `1011`, Frame 1 = `(1 << 16) | 1011`).
3. Upload thumbnail `.mini` via `cmd = 3` (`file_type = 2`, `slot = clip_num`) dan nama via `cmd = 12` (`file_type = 2`, `slot = clip_num`).

### Temuan Ketidaksesuaian Control ID di Implementasi `web/` Saat Ini *(Belum Di-patch)*
Disimpan untuk diperbaiki setelah fase reverse engineering selesai:
1. **Auto Save (`S01:0x0012`):** `web/dvip_client.py` & `web/templates/index.html` memakai `0x00010010` (seharusnya `0x00010012`).
2. **BKG Bus Matte (`S02:0x0082..0x0084`):** `web/dvip_client.py` & `index.html` memakai `0x0002000e..0x00020010` yang ternyata merupakan **Wipe Shade Hue/Sat/Luma**.
3. **Output Routing `HDMI1` vs `SDI1` (`S05:0x000f` / `0x0010`):** di `web/dvip_client.py` & `index.html`, `0x0f` dan `0x10` tertukar (`0x0f` resmi = `outputHdmiSelect`, `0x10` = `outputSDI1`).
4. **HDMI Out 1080 Mode (`S05:0x0017`):** `web/dvip_client.py` & `index.html` memakai `0x00050014` (`gpioutSrc`), seharusnya `0x00050017`.
5. **Multiview Flags (`S05:0x0009..0x000b`):** `mv_autonum`, `mv_label_inf`, `mv_trans_lab` memakai `0x15..0x17` (yang ternyata GPI Delay, GPI Width, HDMI1080), seharusnya `0x0a`, `0x0b`, `0x09`.
6. **Audio Source Enum (`S06:0x0000`):** `index.html` menukar opsi `0=Follow` / `1=External`, seharusnya `0=External`, `1=Follow`.
7. **Audio Enable (`S06:0x0005..0x0006`):** `web/dvip_client.py` & `index.html` memetakan `0x05` sebagai `hdmi_en` (padahal `SDI2AudioEnable`) dan `0x06` sebagai `out_en` (padahal `HDMI1AudioEnable`).

---

## 9. Format Biner `dv%03d.mem` & `input_names.mem` + Hardware Feature-Gating SE-650

### Format Biner User Memory `dv%03d.mem` (`cmd=13` / `cmd=14`)
Ter-verifikasi langsung dari file live `dv001.mem`, `dv002.mem`, dan `dv999.mem` di `10.10.10.92:5002`:
- **Header `20` bytes (`<5I` Little-Endian):**
  `(format_ver = 3, (main_ctrl_ver = 101 << 16) | 8 = 0x00650008, 0x00010001, 1, fw_ver)`
  - Teramati `fw_ver = 0x01050006` (FW `1.5.0.6`) pada `dv001.mem`/`dv002.mem` (`4,868` bytes) dan `0x01070007` (FW `1.7.0.7`) pada `dv999.mem` (`4,916` bytes).
- **Payload `N × 8` bytes:** Array pasangan `(uint32_le full_cid, uint32_le value)` persis seperti format paket RealTime DVIP:
  - `606` pasangan = `4,868` bytes (FW `1.5.0.6`).
  - `612` pasangan = `4,916` bytes (FW `1.7.0.7`, menambah `+4` kontrol di `S02`: `190 -> 194` dan `+2` kontrol di `S06`: `8 -> 10`).
  - Format ini dapat di-parse, di-diff, dan diedit 100% loss-free.

### Format Biner Input Names `input_names.mem` (`cmd=18`)
Ter-verifikasi langsung dari `idx=0` (`/home/se1200/user_data/mems/input_names.mem`) dan `idx=1` (`input_names001.mem`):
- **Ukuran Total:** `576` bytes = `16` record fixed **`36` bytes** (`16 × 36 = 576`).
- **Struktur Tiap Record `36` bytes:**
  - `[0..4]`: `uint32_le byte_len` / ukuran payload string UTF-16LE (teramati `8` untuk `"Input 1"`, `10` untuk `"SDI Out"`, `10` untuk `"HDMI Out"`).
  - `[4..24]`: `20` bytes buffer string **UTF-16LE** (NUL-terminated; sisa byte setelah `0x0000` adalah residu memori yang diabaikan).
  - `[24..36]`: `12` bytes trailer metadata tetap: `08 00 65 00 01 00 01 00 01 00 00 00`.
- **Tabel Default SE-650 (`0x07d400` di `merlin1_processor`):** `Input 1..4`, `Still 1`, `Still 2`, `SDI Out`, `HDMI Out`, `Input 9..16`.

### Hardware Feature-Gating (`SE-650` vs `SE-700` vs `SE-1200`) di `merlin1_processor`
- **Deteksi Model (`0x063a68`):** Membaca `/home/se1200/config/version` (`"%s %d.%d"`):
  - `major=0`: **SE-1200** (`merlin_se1200_ic.bit`)
  - `major=1, minor=0`: **SE-700** (`merlin_se700_ic.bit`, `firmware_se700.bin`)
  - `major=1, minor=1`: **SE-650** (`merlin_se650_ic.bit`, `firmware_se650.bin`)
  - `major=2`: `minor=0` **HS-1200** (`firmware_hs1200.bin`), `1` **YE-100**, `2` **YS-100**, `3` **HS-1300** (ketiganya memakai `merlin_se1200_ic.bit`)
- **Kesimpulan Arsitektur:**
  - `merlin1_processor` menjalankan **engine kontrol DVIP 15-section yang sama** (`CDV_Switcher_Ctrl`, `CDV_Proc_Amp_Ctrl`, `CDV_Keyer_Ctrl`, `CDV_Chroma_Key_Ctrl`, `CDV_Mask_Ctrl`, `CDV_PinP_Ctrl`, `CDV_Wipe_Ctrl`, `CDV_Audio_Ctrl`, `CDV_Still_Ctrl`, `CDV_Clip_Ctrl`, `CDV_Dsk_Trans_Ctrl`, `CDV_Ftb_Ctrl`) pada semua model, dan mengekspos seluruh `612` kontrol di SE-650 FW `1.7.0.7`.
  - Perbedaan khusus SE-650 terletak pada:
    1. **Bitstream FPGA (`merlin_se650_ic.bit`) & I/O fisik:** 4 video input (2× SDI + 2× HDMI + 2 Still), 1× SDI Out + 1× HDMI Out, audio codec `adau1361`.
    2. **Firmware Panel MCU (`firmware_se650.bin`):** tanpa tombol fisik Input 5–6, `CLIP`, `DSK AUTO`, `FTB`; tombol `LOGO ON/OFF` langsung ke DSK1 (`S02:0x005b`).
    3. **Pohon Menu OSD:** memakai varian menu `CMenu_PinP`, `CMenu_PinP_Keyer`, `CMenu_DSK` (berbeda dari `CMenu_se1200_*`).
    4. **Tabel Nama Input Default (`0x07d400`):** 4 input + 2 still + SDI Out + HDMI Out.
