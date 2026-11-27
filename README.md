# OmniDrive — All-in-One Storage Suite (Cross-Platform)

## ⚠️ PEMBAGIAN PRODUK — BACA DULU (klarifikasi user, voice call 2026-11-26 15:44–15:48 WIB)

**Aplikasi UTAMA = DESKTOP (Windows + Linux). Bukan browser.**

| | **Desktop — OmniDrive (APLIKASI UTAMA)** | **Web / Browser (BUKAN aplikasi utama)** |
|---|---|---|
| Bentuk | Installer Windows `.exe` (NSIS) / `.msi` dan Linux `.deb` / `.AppImage`, aplikasi Tauri v2 native | Halaman web / Space prototype |
| Fungsi | **SEMUA fitur penuh**, setara gabungan StableBit + Air tools: DrivePool (pool lokal, duplikasi, balancing), CloudDrive terenkripsi, Scanner (SMART/surface/evakuasi), Explorer dual-pane, Cluster multi-cloud, Live Drive mount, Cloud Analyzer, Sync + scheduler, License, Auto-update | **Hanya 2 fungsi:** (1) **Panel CONFIG** — pengaturan, lisensi, akun, remote config; (2) **DEV VIEW** — tempat tier Dev melihat logs, status, diagnostics |
| Akses disk/cloud fisik | Ya — core Rust jalan lokal di OS user | Tidak — web tidak menyentuh disk/cloud fisik user |
| Siapa yang pakai | Semua user (Free/Trial/Premium/VIP/Dev) | Admin/config + Dev |

> Space/prototype browser yang pernah dibuat itu **cuma console prototype & panel config/dev-view**, bukan produknya. Produknya adalah installer desktop di atas. Jangan tertukar.

Gabungan 7 produk jadi 1 aplikasi:
- **StableBit DrivePool** → Pool lokal: gabung banyak disk jadi 1 virtual drive, duplication x2/x3, balancing, hierarchical pool, file placement rules
- **StableBit CloudDrive** → Virtual drive terenkripsi di cloud: AES-256, adaptive cache, prefetch, metadata pinning, self-healing
- **StableBit Scanner** → SMART monitoring, surface scan, suhu, evakuasi otomatis file dari disk rusak ke pool sehat
- **Air Explorer** → Dual-pane file manager 40+ provider, cloud-to-cloud transfer tanpa buffer lokal, sync Mirror/Bidirectional/Backup, scheduler, CLI
- **Air Cluster** → Gabung banyak akun cloud jadi 1 cluster volume (3x15GB=45GB), distribusi file otomatis, redundansi antar-cloud
- **Air Live Drive** → Mount cloud jadi drive lokal (Z: di Windows, Finder di macOS, FUSE di Linux), edit langsung tanpa download penuh
- **Air Cloud Analyzer** → Sunburst usage, file terbesar, duplikat, filter tipe/tanggal, global search, cleanup tanpa download file

## Stack (dipilih karena cross-platform beneran)
- **Shell:** Tauri v2 (Windows / macOS / Linux / Android) — kecil (~10MB), bukan Electron
- **Core:** Rust — `crates/core` : pool, cloud, scanner, analyzer, sync, mount
- **Cloud backend:** rclone engine (40+ provider: GDrive, OneDrive, Dropbox, MEGA, S3, WebDAV, SFTP, dll) — jangan bikin provider dari nol
- **Mount:** WinFsp (Windows) / macFUSE+FUSE-T (macOS) / FUSE3 (Linux) — abstraksi di `crates/core/src/mount`
- **Local pool:** file-level pooling (bukan block-level/kernel driver di v1) — aman, portable, file tetap NTFS/ext4 biasa kayak DrivePool
- **Scanner:** SMART via smartctl + surface read scan terjadwal, throttling suhu & I/O
- **DB:** SQLite (rusqlite) — akun (token di OS keychain, BUKAN plain), pool config, sync jobs, analyzer index
- **Encryption:** AES-256-XTS untuk CloudDrive, Argon2id KDF, client-side only (trust-no-one)

## Roadmap
- **Fase 1 (MVP):** Explorer dual-pane + akun rclone + sync/scheduler + Analyzer
- **Fase 2:** Cluster (pool cloud) + Live Drive mount + cache adaptif
- **Fase 3:** Pool lokal + duplication/balancing + Scanner SMART/surface + evakuasi
- **Fase 4:** CloudDrive terenkripsi penuh + hierarchical hybrid pool (lokal+cloud) + remote control LAN

## Struktur
```
apps/desktop/        Tauri v2 app (UI React/TS)
crates/core/src/
  pool/              DrivePool engine: balancing, duplication, placement
  cloud/             CloudDrive + Cluster: enkripsi, cache, distribusi
  scanner/           SMART, surface scan, suhu, evakuasi
  analyzer/          Index metadata, duplikat (hash), sunburst data
  sync/              Sync engine Explorer: mirror/bi/backup, scheduler
  mount/             Live Drive: WinFsp / FUSE abstraction
docs/BLUEPRINT.md    Mapping fitur lengkap + keputusan arsitektur
```

## v0.2 — Ringan, Installer, Auto-Update, License
- **Ringan:** core Rust sinkron std-only (deps: serde, aes-gcm, argon2), release profile LTO+strip+opt-level "s"; UI React murni tanpa library UI berat — bundle web terverifikasi 148,9 kB JS (48,3 kB gzip).
- **Connect ke semua cloud:** lewat rclone (40+ provider) — `rclone config` untuk OAuth/remote.
- **Windows + Linux installer:** Tauri bundle NSIS/MSI (Windows) + deb/AppImage (Linux), dmg bonus. Lihat BUILD.md & UPDATE.md.
- **Update via app + auto-update:** endpoint GitHub Releases + dialog updater dikonfigurasi; pubkey masih PLACEHOLDER — ikuti UPDATE.md sebelum rilis.
- **License:** Free / Trial 14 hari / Premium / VIP (5 device, hybrid, remote, priority update) / Dev (semua + full logs & diagnostics). Detail: LICENSE.md.
- **Daemon scheduler:** `omnidrive daemon` menjalankan SyncJob bercron 5-field.
- **Mount asli:** `rclone mount` terkelola (WinFsp/FUSE), Free maks 1 mount.

## v0.3 — UI/UX Desktop Real + Engine Lokal Tanpa Instalasi Tambahan

### Yang berubah besar
UI sebelumnya adalah kerangka statis (halaman berisi paragraf). Sekarang aplikasi desktop punya
**11 halaman fungsional** yang seluruhnya membaca data nyata dari engine Rust di bawahnya.

### Halaman
| Halaman | Isi |
|---|---|
| **Dashboard** | Kapasitas/terpakai/bebas, jumlah file terlindungi, peringatan kesehatan (file kurang salinan, disk rusak), ringkasan pool, daftar drive ter-mount |
| **Pools** | Buat pool (x1/x2/x3 duplikasi), kartu disk dengan bar penggunaan, aturan penempatan file (pola ke disk + rentang ukuran), browse file pool dengan chip salinan, verifikasi integritas, perbaikan salinan, penyeimbangan, tambah/lepas disk, mount drive |
| **Explorer** | Dual-pane: sumber (folder lokal, disk, pool, cloud remote) ke tujuan, breadcrumb, filter, salin/pindah, rename, hapus, buat folder, deteksi drive |
| **Cluster** | Volume gabungan multi-member (folder lokal + remote cloud) dengan redundansi |
| **Mounts** | Drive letter virtual: **filesystem gabungan pool** (rclone union + WinFsp — satu namespace berisi semua file dari semua disk), folder biasa, atau satu disk anggota |
| **Scanner** | SMART (bila smartctl ada), surface scan dengan progress + throttle, evakuasi file dari disk rusak |
| **Analyzer** | Sunburst kategori + donut tipe file, file terbesar, grup duplikat (SHA-256), byte yang bisa dihemat, pembersihan duplikat di pool |
| **Sync** | Job Mirror/Bidirectional/Backup, aturan konflik, cron 5-field, jalankan sekarang, riwayat eksekusi |
| **License** | Tier aktif, matriks fitur per tier, batas penggunaan, aktivasi kunci |
| **Settings** | Info aplikasi, diagnose komponen (rclone/smartctl/mount backend), pemeriksaan pembaruan |
| **Dev Logs** | Log aplikasi (tier Dev) |

### Engine (Rust, `crates/core`)
- **Pool** (`pool/mod.rs`): layout `<disk>/OmniPool/<pool-id>/...`, duplikasi per file, pemilihan disk
  berdasarkan ruang kosong + aturan penempatan, indeks file lintas disk, **verifikasi** (jumlah salinan dan
  ukuran tiap copy), **perbaikan otomatis** salinan hilang, **penyeimbangan**, statistik.
- **Drive letter tanpa driver** (`drive.rs`): Windows memakai `subst` (bawaan Windows) dengan fallback
  `DefineDosDeviceW` untuk folder biasa; **pool memakai filesystem gabungan sungguhan** (rclone `union` + WinFsp), bukan junction/symlink. Linux/macOS
  memakai symlink. Tidak ada WinFsp/FUSE yang wajib dipasang.
- **Explorer** (`explorer.rs`): browse dan transfer antar folder lokal, pool, dan remote cloud.
- **Analyzer** (`analyzer/`): kategori file, sunburst, duplikat berbasis SHA-256, byte yang bisa direbut.
- **Scanner** (`scanner/`): SMART via smartctl (opsional), surface scan, evakuasi disk rusak.
- **Sync** (`sync/`): store job + riwayat, cron 5-field tervalidasi (`scheduler::validate_cron`).
- **Store** (`store.rs`): JSON atomik di `~/.omnidrive` (pools, sources, mounts, clusters, jobs, history).

### Verifikasi
- `cargo test` di `crates/core`: **46 test hijau** (pool, duplikasi, verifikasi, perbaikan, aturan,
  explorer, analyzer, scanner, scheduler, lisensi, drive letter).
- UI: `npm run build` (tsc + vite) -- bundle web sekitar 230 kB JS (68 kB gzip) + 15 kB CSS.
- Installer Tauri (NSIS/MSI/deb/AppImage) harus dibangun di mesin dengan Visual Studio C++ Build Tools
  (atau toolchain Rust + WebKitGTK di Linux) -- lihat BUILD.md.

## v0.3.1 — Installer "sekali pasang, langsung jalan"

### Masalah yang diselesaikan
v0.3 masih menyisakan dua dependensi luar: **rclone** (cloud provider) dan **smartmontools**
(data SMART). Pengguna harus install sendiri sebelum fitur tersebut aktif.

### Solusi
- **Binary dibundel ke dalam installer.** `rclone` (MIT) dan `smartctl` (smartmontools, diekstrak dari
  paket installer resminya) ditaruh di `apps/desktop/src-tauri/resources/tools/<tool>/` dan ikut
  terpasang bersama aplikasi lewat `bundle.resources` di `tauri.conf.json`.
- **Resolusi tool otomatis** (`crates/core/src/tools.rs`): urutan pencarian
  1. env override (`OMNIDRIVE_RCLONE` / `OMNIDRIVE_SMARTCTL`)
  2. binary yang dibundel (dekat executable, atau di source tree saat dev)
  3. `PATH` sistem
- **Semua pemanggilan memakai tool ter-resolve**: `RcloneProvider`, `RcloneMountBackend`,
  `read_smart`, `discover_rclone_remotes`.
- **Konfigurasi rclone milik aplikasi**: remote disimpan di `~/.omnidrive/rclone.conf`
  (`RCLONE_CONFIG`), tidak menyentuh konfigurasi rclone milik user. Tombol "Tambah akun cloud"
  di halaman Settings membuka `rclone config` dalam jendela konsol sendiri.
- **Halaman Settings** menampilkan status tiap tool: tersedia/tidak, path, dan asalnya
  (terbundel atau sistem).

### Skrip pengambilan binary (untuk build, bukan untuk pengguna)
```powershell
pwsh -File scripts/fetch-optional-tools.ps1   # Windows (pakai 7-Zip untuk ekstrak smartctl)
bash scripts/fetch-optional-tools.sh          # Linux/macOS
```
Checksum diverifikasi (SHA256SUMS untuk rclone, MD5 resmi untuk smartmontools). Binary **tidak**
di-commit ke git — jalankan skrip sebelum `npx tauri build`.

### Verifikasi
- `omnidrive tools` → `rclone: .../resources/tools/rclone/rclone.exe (Terbundel di aplikasi)`,
  `smartctl: .../resources/tools/smartmontools/smartctl.exe (Terbundel di aplikasi)`.
- `smartctl --scan` dari binary bundled berhasil mendeteksi 4 disk fisik mesin ini.
- `cargo test` 51 test hijau; `cargo build` aplikasi desktop bersih; installer NSIS dibangun di
  mesin ini (lihat BUILD.md).

## Peta fitur: StableBit → OmniDrive

| Fitur StableBit | Status OmniDrive | Catatan |
|---|---|---|
| **Dark Mode / Light / High Contrast** | ✅ Selesai | Settings → Tampilan: gelap, terang, high-contrast, atau ikut sistem |
| **Multiple Pool Support** | ✅ | Beberapa pool, tiap pool jadi drive virtual sendiri, semua setelan per-pool |
| **Pooled Data in Standard NTFS Files** | ✅ | File biasa di `<disk>/OmniPool/<pool-id>/…` — bisa dibaca PC lain tanpa OmniDrive |
| **Pooled disks tetap bisa dipakai untuk data non-pool** | ✅ | Yang diubah hanya satu folder tersembunyi; isi lain tidak disentuh |
| **Tanpa format ulang saat menambah disk** | ✅ | Folder/-disk apa pun langsung masuk pool |
| **Add/Remove disk kapan saja** | ✅ | Melepas disk **memindahkan file-nya** ke disk lain (tidak ada data tertinggal) |
| **Easy & Flexible File Duplication** | ✅ | Duplikasi global x1/x2/x3 **+ per folder** (folder paling spesifik menang) |
| **Per Folder Balancing / Folder Placement Rules** | ✅ | Aturan penempatan per pola file **dan** per folder + pengulairean ke disk tertentu |
| **Drive Usage Limiter** | ✅ | Kuota per disk (persen &/atau GB): file baru tidak ditaruh di disk yang sudah penuh |
| **Data Recovery** | ✅ | File pool tersimpan sebagai file biasa — colok disk ke PC mana pun, file langsung ada |
| **Automatic Updating (signed)** | ✅ | `tauri-plugin-updater`: cek → unduh (verifikasi signature) → pasang → restart |
| **Installer sekali pasang** | ✅ | rclone + smartmontools ikut terpasang di dalam installer |
| **Hierarchical Pooling** | ⚠️ Sebagian | Pool bisa berisi member lokal + remote cloud (cluster/hybrid). Pool-di-dalam-pool perlu driver kernel |
| **Hybrid Pool (local + cloud)** | ⚠️ Sebagian | Cluster menyatukan folder lokal + remote cloud dengan redundansi. Penulisan langsung ke cloud butuh driver |
| **StableBit Scanner Integration** | ✅ | SMART + surface scan + **evakuasi otomatis** file dari disk rusak ke disk sehat |
| **Remote Control via LAN (Kerberos)** | ❌ | Butuh server LAN + autentikasi Windows; belum ada (fitur lisensi VIP masih placeholder) |
| **Advanced File System (CoveFS)** | ⚠️ Sebagian | Volume gabungan + hot-swap + duplikasi sudah ada (WinFsp/FUSE + rclone union). Yang belum: oplock/USN/read-ahead kernel (butuh driver sendiri) |
| **Plug-in balancing (.NET)** | ❌ | Butuh host .NET di dalam app — tidak cocok dengan binary Rust ringan |
| **Balancing real-time di kernel** | ⚠️ Sebagian | Rebalance & perbaikan berjalan saat dipicu (verifikasi/perbaikan/seimbangkan), bukan real-time seperti kernel driver |
| **ARM64 native** | ⚠️ Sebagian | Toolchain & CI bisa target aarch64; rclone arm64 ikut dibundel per platform (belum diverifikasi di sini) |
| **Multi-language** | ⚠️ Sebagian | UI berbahasa Indonesia; i18n penuh belum ada |
| **StableBit Cloud (dashboard, notifikasi, statistik, live sync)** | ❌ |, butuh layanan cloud; OmniDrive 100% lokal & offline |
| **Notifications (push/email/SMS)** | ❌ | Notifikasi lokal (toast + peringatan dashboard) sudah ada; kanal cloud belum |
| **Centralized License Management** | ⚠️ Sebagian | Lisensi lokal (key ditandatangani, offline). Manajemen terpusat butuh server |
| **Enhanced Update Delivery / release channels** | ⚠️ Sebagian | Endpoint + signing sudah ada; channel priority per tier belum |

### Yang secara teknis mustahil tanpa driver kernel
StableBit DrivePool/CloudDrive memakai **CoveFS** — filesystem kernel-mode yang menyatukan banyak disk
menjadi satu volume dengan oplock, USN journal, read-ahead, dan balancing real-time. OmniDrive memakai
pendekatan **file-level** (file NTFS biasa per disk), jadi:

- volume gabungan sudah **filesystem sungguhan** (WinFsp/FUSE), tapi semaphore & cache kernel seperti CoveFS belum ada;
- balancing berjalan saat dipicu, bukan每 setiap I/O;
- tidak ada oplock/USN journal/read-ahead kernel.

Konsekuensinya: data tetap 100% bisa dipulihkan dengan PC lain, tetapi beberapa claim performa
StableBit tidak bisa ditiru tanpa signed kernel driver (Windows) atau FUSE (Linux/macOS).

## v0.3.2 — Fitur ala StableBit + update in-place

### Fitur StableBit yang ditambahkan
| Fitur | Implementasi |
|---|---|
| **Dark / Light / High Contrast mode** | Settings → Tampilan: gelap, terang, high-contrast, atau ikut sistem (CSS token, tersimpan per perangkat) |
| **Duplikasi per folder** | Tab "Duplikasi per folder" di pool: folder paling spesifik menang (`Movies` → x3, `Movies/4K` → x2, default pool) |
| **Per Folder Balancing** | Aturan penacements now bisa dibatasi ke satu folder (`Movies/*.mkv` → disk tertentu) |
| **Drive Usage Limiter** | Kuota per disk (persen &/atau GB). Penempatan otomatis menghindari disk yang sudah penuh; tombol "Terapkan kuota" memindahkan file keluar dari disk yang melewati batas |
| **Add/Remove disk tanpa data tertinggal** | Melepas disk **memindahkan file-nya** ke disk lain (migrasi), bukan meninggalkan file terlantar |
| **Scanner + evakuasi** | Evakuasi otomatis memindahkan file dari disk rusak ke disk sehat |

### Update tanpa uninstall/install ulang
Dua jalur, keduanya upgrade in-place:

1. **Dari dalam aplikasi** — Settings → Pembaruan aplikasi: periksa → unduh (signature diverifikasi)
   → pasang → mulai ulang. Data pengguna (`~/.omnidrive`) tidak tersentuh.
2. **Jalankan installer baru di atas installer lama** — `OmniDrive_0.3.2_x64-setup.exe` di atas
   versi sebelumnya: NSIS menutup app yang sedang berjalan, menimpa file, dan **mempertahankan
   seluruh data**. Tidak perlu uninstall dulu. (Sudah diuji di mesin ini: 0.3.0 → 0.3.1 → 0.3.2.)

### Perbaikan
- Folder data aplikasi di Windows kini memakai `USERPROFILE` (bukan `HOME`) — CLI yang dijalankan dari
  Git Bash sebelumnya menulis ke `C:\c\Users\...` sehingga app dan CLI memakai state berbeda.
- Field baru di `pools.json` punya `#[serde(default)]` → pool lama tetap bisa dibaca saat upgrade.
