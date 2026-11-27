# Dependency map — dipakai ulang, bukan ditulis ulang

Riset 2026-11-27. Prinsip: **pakai yang kompetitor pakai** (rclone, Dokan/WinFsp, smartctl),
biarkan yang niche kita tulis sendiri.

## Yang sudah ada di repo
`rclone` (biner eksternal, `tools.rs`), `smartctl`, Tauri v2, `serde`/`serde_json`,
`aes-gcm`, `argon2`. Target dir sudah ada → repo pernah di-build di mesin lain.

## 1. rclone — backbone (0 dependensi baru, Toolchain sudah ada)

Hampir semua fitur "Air" bisa didapat dari rclone yang **sudah** dipakai repo ini:

| Fitur target | Command/fitur rclone | Status di OmniDrive |
|---|---|---|
| Cloud jadi drive letter (Air Live Drive) | `rclone mount` + `--vfs-cache-mode full` | ✅ ada (`mount/`) |
| **1 volume gabungan SSD+HDD+cloud** (DrivePool hybrid) | **`union` remote** — upstream bisa **local path** *atau* remote; tag `:ro` `:nc` `:writeback`; `action_policy`/`create_policy` (default `epmfs` = existing path first) | ❌ belum |
| Adaptive cache + prefetch (CloudDrive) | `--vfs-cache-mode full`, `--vfs-cache-max-size`, `--vfs-read-chunk-size`, `--vfs-read-ahead`, `--network-mode` | ⚠️ cache sendiri (LRU) |
| Background upload (Air Live Drive) | `--transfers`, `--buffer-size`, global `--tpslimit` | ❌ belum |
| Sync mirror/bidi + conflict (Air Explorer) | `rclone sync` + **`rclone bisync`** (v1.58+): compare `size,modtime,checksum`, `--conflict-resolve newer/older/larger`, `--backup-dir1/2`, `--max-delete` safety | ⚠️ engine sendiri (Mirror/Bidi/Backup) |
| Cloud→cloud tanpa lewat PC (Air Explorer) | `rclone copy remote1: remote2:` (server-side bila provider mendukung) | ⚠️ `explorer.rs` |
| Pooling akun cloud + write policy (Air Cluster) | union `create_policy` + `rclone about remote:` (free space per akun) | ⚠️ `cluster/` |
| Scan metadata-only (Air Cloud Analyzer) | `rclone lsf -R --json`, `rclone size` (tanpa download) | ⚠️ `analyzer/` |
| **Duplikat lintas cloud tanpa download** | **`rclone hashsum`** (hash diminta ke provider; `--download` = fallback), `rclone md5sum`/`sha1sum` | ❌ belum |
| Verifikasi integritas (CloudDrive checksum) | `rclone check` (hash/checksum), `--checksum` | ⚠️ `verify()` lokal |
| Encrypted container (CloudDrive) | `rclone crypt` (isi + nama terenkripsi) | ⚠️ `cloud/` (aes-gcm sendiri) |
| Remote control (StableBit RC) | `rclone rc` (HTTP RC API) | ❌ belum |

**Temuan kunci:** `union` + `rclone mount` memberi **satu drive letter** berisi SSD+HDD+cloud
tanpa menulis kernel driver. `create_policy=epmfs` ≈ "baca dari lokal dulu" (persis
DrivePool/CloudDrive hybrid).局限: union bukan filesystem merged sungguhan (DrivePool
memakai kernel FS), dan `rclone crypt` bukan AES-256 round-trip seperti CloudDrive.

**Lisensi:** rclone = GPL-3.0. Repo sekarang treating rclone sebagai **tool eksternal
yang di-install user** (bukan di-bundle) → itu pilihan yang benar secara lisensi.
Jangan bundle rclone ke dalam installer tanpa memenuhi GPL.

## 2. Crate Rust — hanya kalau kita menulis layer FS sendiri

| Crate | Versi | Untuk |
|---|---|---|
| `winfsp` | 0.13.2 | Binding Rust untuk WinFSP (Windows mount user-space). Alternatif: Dokan (Air Live Drive) — tapi Dokan butuh binding C, `dokan-rs` tidak ada di crates.io |
| `fuser` | 0.19.0 | FUSE untuk Linux/macOS (butuh macFUSE di macOS) |
| `notify` | 9.0 | Watcher filesystem → deteksi file baru di folder Downloads (trigger tiering) |
| `keyring` | 4.2 | Token OAuth di Windows Credential Manager (repo sekarang JSON!) |
| `rusqlite` | 0.43 | Katalog/index (repo sekarang JSON atomic write) |
| `blake3` | 1.8 | Hash cepat untuk index file (sha2 sudah dipakai di `analyzer/`) |
| `walkdir` | 2.5 | Rekursi (repo sudah punya `walk_files` sendiri → **jangan ditambah**) |
| `cron` | 0.17 | Parser cron (repo sudah punya parser sendiri → **jangan ditambah**) |

Aturan main: kalau repo sudah punya helper-nya (`walk_files`, `glob_match`, parser cron,
`sha256_hex`), pakai itu. Tambah crate hanya kalau memang tidak ada.

## 3. Yang TIDAK kita tiru
- SDK native per provider (40+ cloud) → rclone sudah menutupnya.
- Download manager sendiri → bukan inti produk; pakai `rclone copy`/`aria2` terpisah.
- Kernel filesystem (CoveFS) → mustahil tanpa driver; tidak sepadan.
- Auto-hapus duplikat tanpa konfirmasi → data loss.

## 4. Urutan dependency (kalau butuh)
1. `rclone` (sudah ada) — union + mount + bisync + hashsum → 80% fitur "Air".
2. `notify` — watcher Downloads + trigger tiering.
3. `keyring` — token aman (sudah masuk requirement "BUKAN plain").
4. `rusqlite` — katalog (index besar, query by age/type/tier).
5. `winfsp`/`fuser` — **hanya** kalau union mount ternyata tidak cukup (butuh write-through
   ke pool + duplikasi real-time).

## 5. Bukti dari binary: StableBit DrivePool 2.3.15 (x64)

Installer diambil dari `covecube.download` (54 MB), **tidak dijalankan**: struktur WiX Burn
→ 2 CAB → MSI (`a2`, OLE compound) → `cab1.cab`. Isi MSI = dependency asli produk.

| Komponen | File | Arti |
|---|---|---|
| **Kernel minifilter** | `covefs.sys` (327 KB) | REA: import `fltmgr.dll` (`FltGetFilterInformation`, …) + `ntoskrnl.exe` (176 import, 3 DLL) → **minifilter FltMgr**, build per-OS: win7, win8, win8.1, win10, **ARM64** |
| **Virtual disk driver** | `covefs_disk.sys` (+ `.inf`/`.cat` signed) | driver disk virtual untuk volume pool |
| **App layer** | `DrivePool.UI.exe`, `DrivePool.Service.exe`, `dpcmd.exe` | **.NET Framework 4.8** (`mscoree`, `BSJB`, `TargetFramework=.NETFramework,Version=v4.8`) → WinForms + **Telerik** (Telerik.Windows.Controls*.dll ~4 MB) |
| **Native core** | `Cove.Native.dll`, `Cove.Unmanaged.dll`, `Cove.Unmanaged_ARM64.dll`, `DrivePool.Service.Native.exe` | C++/mixed-mode, build terpisah per arsitektur |
| **Cloud client sendiri** | `StableBit.Cloud.Client.Library.dll` (1.9 MB) | HTTP/OAuth sendiri, bukan SDK pihak ketiga |
| **Integrasi Storage Spaces** | `DrivePool.Wss61/62/63.dll` + `StableBitDrivePool.Wss62.addin` | plug-in sebagai provider WSS (Win8.1/10/11) |
| **Plugin balancing** | `Covecube.DiskSpaceEqualizerPlugin`, `CovecubeInc.OrderedFilePlacementPlugin`, `CovecubeInc.SSDOptimizerPlugin` | Balancing Settings = framework plugin (.NET) — cocok dengan halaman fitur |
| Runtime | `msvcp140`, `vcruntime140`, `ucrtbase`, `concrt140`, api-ms-win-* stubs | VC++ redist dibundel di MSI |
| UI/JSON | `Newtonsoft.Json.dll`, `Microsoft.WindowsAPICodePack.dll` | |

**Tidak ada:** rclone, Dokan, Go runtime, Electron/CEF, Python, Node.

### Konsekuensi untuk OmniDrive
1. StableBit **tidak** menyewa apa pun di layer I/O: kernel driver sendiri + .NET + client
   cloud sendiri. Itu harga "kita optimizer" — 10+ tahun.
2. Kernel mode di Win10/11 x64 butuh **driver signing (attestation)** → alasan sempurna
   kenapa StableBit & Air Live Drive (Dokan) sama-sama butuh instalasi driver. Posisi
   "OmniDrive = nol driver" jadi **diferensiasi nyata**, bukan sekadar slogan:
   StableBit pasang 2 kernel driver, Air Live Drive pasang Dokan — kita nol.
4. File-level pooling kita persis mengikuti layout mereka (file NTFS biasa di folder
   tersembunyi), tapi tanpa minifilter → view gabungan kita terbatas (junction per folder
   top). Itu **trade-off yang sadar**, bukan kelalaian.
5. Arsitektur hybrid (rclone union / mount) **menghindari** biaya driver signing; itu
   jalur yang benar untuk tahap sekarang.
6. .NET Framework 4.8 = Windows-only. Rust + Tauri (repo kita) = cross-platform — beda lain.
7. Insight: **Windows Storage Spaces** punya tiering hot/warm/cold sendiri; DrivePool pernah
   mengintegrasikannya lewat add-in WSS (`DrivePool.Wss6x.dll`). Kalau mau "tiering native
   Windows" tanpa driver sendiri, Storage Spaces + ReFS adalah opsi — tapi butuh admin +
   Windows-only + hanya ReFS.

### Air (tidak terunduh)
Situs Air Cloud Tools memakai JS anti-bot (`wsidchk`/`pdata` fingerprint), jadi file
installer tidak bisa diambil tanpa browser. Yang diketahui:
- winget manifest Air Explorer 6.0.0 → `Installer Type: nullsoft` (**NSIS**),
  installer URL `https://www.airexplorer.net/downloads/AirExplorer-OnlineInstaller.exe`.
- FAQ Air Live Drive: memakai **Dokan Library** (Windows) + **Apple File Provider** (macOS).
- Stapel internal Air belum terverifikasi (tidak ada binarynya di tangan).

