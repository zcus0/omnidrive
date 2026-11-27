# Competitive teardown — cara kerja StableBit & Air Cloud Tools

Riset: 2026-11-27, sumber = halaman fitur resmi (stablebit.com, aircloudtools.com,
airexplorer.net, airlivedrive.com, aircluster.org).

Dua vendor berbeda: **StableBit** (covesphere) = DrivePool, CloudDrive, Scanner.
**Air Cloud Tools** = Air Explorer (2015), Air Live Drive (2018), Air Cluster (2019),
Air Cloud Analyzer (2026).

## Ringkas: siapa pakai apa teknologi

| Produk | Nature | Teknologi kunci | Drive letter? |
|---|---|---|---|
| StableBit DrivePool | kernel FS | CoveFS, file-level pool di atas NTFS/ReFS biasa | Ya (pool = 1 volume) |
| StableBit CloudDrive | kernel FS | emulasi SCSI disk sungguhan, NTFS asli, chunked AES-256 | Ya (1 cloud drive = 1 disk) |
| StableBit Scanner | user-space + SMART | surface scan, damage assessment, file recovery | Tidak |
| Air Explorer | app | dual-pane, transfer via PC, scheduler, CLI | Tidak |
| Air Live Drive | driver | **Dokan** (Windows), File Provider (macOS), cache lokal | Ya (1 cloud = 1 letter) |
| Air Cluster | app | pooling akun cloud, write policy | **Tidak** (sengaja; itu Urusan Air Live Drive) |
| Air Cloud Analyzer | app | metadata-only scan via API cloud | Tidak |

**Pola penting:** hanya StableBit yang kernel-level. Semua produk Air = user-space
kecuali Air Live Drive yang pakai Dokan (driver FUSE-like, ~2 MB, bukan kernel filter).

## StableBit

### DrivePool (v2.3.2)
- Pool = gabungan disk → 1 volume; file disimpan sebagai **file NTFS/ReFS biasa** di
  folder tersembunyi tiap member. Tidak ada format RAID, tidak ada DB → disk bisa
  dicabut & dibaca PC lain.
- **Duplication**: per-folder, real-time (replikasi paralel ke beberapa disk),
  background only saat admin berubah atau problem terdeteksi.
- **Balancing**: "monitoring file usage in real-time"; beberapa algoritma balancing
  berinteraksi (Balancing Settings), plug-in .NET. Balancing tidak pernah lock file.
- **File placement**: pattern + folder scope → tentukan disk mana.
- **Hierarchical pooling**: pool dari pool; tiap level punya rules sendiri;
  **hybrid local/cloud**: "always tries to read your data from a local drive (when possible)".
- Drive usage limiter (quota %/bytes), integrasi Scanner → **evakuasi file dari disk
  rusak** sebelum mati, balancing dihindari untuk drive overheat.
- Tidak ada auto-tier berbasis umur akses. Tidak ada email/SMS alert di halaman fitur.

### CloudDrive (v1.2.3)
- **Virtual hard drive sungguhan** (emulasi SCSI, Plug&Play, kernel-level, bukan shell
  extension/redirector). Size 128 MB–1 PB, resize online.
- Enkripsi **round-trip**: data terenkripsi saat ditulis, tidak pernah ada di disk
  lokal maupun cloud dalam bentuk plaintext. Chunked + checksum per chunk +
  **upload verification** (retry upload korup; default off, opsional).
- **Adaptive caching**: "learns which data you access most frequently and stores it
  locally". + **Prefetcher** (pre-download data yang akan dibaca → streaming mulus).
- **Metadata pinning**: parser NTFS mandiri untuk pin metadata + index direktori ke
  cache lokal → mount cepat & listing tanpa download.
- Provider = 20+ (S3, B2, R2, Dropbox, GCS, Azure, OneDrive, iDrive, Wasabi…) + local
  disk + file share. Bikin **encrypted container lokal**.
- Bisa **dilepet DrivePool**: pool beberapa cloud drive, duplication lintas provider,
  placement per-folder ke cloud/local tertentu, hybrid pool.

### Scanner (v2.6.3)
- Continuous surface scan, SMART monitoring, **damage assessment** (file mana yang
  rusak), file recovery (partial/full), termasuk ke integrasi DrivePool (evakuasi).

## Air Cloud Tools

### Air Explorer
- Dual-pane multi-cloud file manager. 40+ cloud.
- **Cloud→cloud transfer lewat PC** (bukan via server mereka; FAQ eksplisit).
- Sync: **mirror / bidirectional**, antar cloud (OneDrive↔Dropbox, GDrive↔S3) atau
  PC↔cloud; **Task Scheduler**; **CLI** (Pro); enkripsi content + filename (Pro).
- Free: 1 akun per cloud; Pro $21/thn / $42 seumur hidup.

### Air Live Drive
- **Mount cloud sebagai drive** (Windows: Dokan; macOS: File Provider).
  "No sync queues and no duplicates" — file tetap di cloud, dibuka on-demand.
- Cache lokal opsional (atur besar & lokasi), background upload, integrasi context
  menu Explorer (share link, open in browser, stream video).
- Free: 1 drive per cloud, maks 3 drive. Pro $17/thn / $25 seumur hidup.

### Air Cluster
- **Pooling beberapa akun cloud jadi 1 volume unified** (3×15GB = 45GB).
- **Tidak bikin drive letter** — cluster hidup di dalam app; drive letter = Air Live Drive.
- File existing tidak dipindah; saat akun ditambah, isinya "muncul" di cluster.
- **Write policy**: "fill the accounts in order" atau "keep free space balanced";
  kalau akun penuh → simpan ke yang masih ada ruang.
- Sync: mirror / mirror-update / update / bidirectional + filter (nama, ukuran, tanggal)
  + report per sync; scheduler (once/daily/weekly/monthly) + email hasil.
- Search lintas semua akun (termasuk cari duplikat), CLI, enkripsi (Pro).

### Air Cloud Analyzer (2026, baru)
- Scan **metadata only** (nama/ukuran/tanggal via API cloud) → **tanpa download**.
- Sunburst charts, Top Files, File Types, filter **Date Files** ("find old, untouched
  files by date to decide what to keep or archive"), global search lintas cloud+local,
  **Duplicate Finder** lintas platform. Scan disk lokal juga dengan detail yang sama.

## Implikasi untuk OmniDrive

### 1. Yang sudah kita punya (dan memangKg ada di kompetitor)
- Pool file-level + duplication + placement rules + balancing + quota + verify/repair
  = **DrivePool** (minus kernel FS).
- Explorer dual-pane + transfer antar source + sync mirror/bidi + cron = **Air Explorer**.
- Cluster multi-member + redundancy = **Air Cluster**.
- Analyzer (sunburst, largest, duplikat SHA-256, reclaimable) = **Air Cloud Analyzer**.
- Mount cloud via rclone = **Air Live Drive**.
- Scanner SMART + surface scan + evakuasi = **StableBit Scanner**.

### 2. Gap yang nyata
| Gap | Kenapa penting | Perkiraan |
|---|---|---|
| Umur file hilang saat dipindah | blocker tiering by age | ✅ sudah diperbaiki (fsutil::copy/move_preserving_mtime) |
| Auto-tier by age (SSD→HDD→cloud) | **tidak ada di kompetitor** (Air Analyzer cuma *menemukan* file lama; DrivePool tak ada tier age) | 1 modul + katalog |
| Merge cloud multi-provider jadi 1 drive letter | CloudDrive (kernel) vs rclone mount (1 remote = 1 letter) | butuh union/aggregate mount |
| Duplication lintas provider | DrivePool+CloudDrive bisa | butuh routing antar remote |
| Metadata pinning (mount cepat tanpa download) | CloudDrive punya; Air Live Drive cache saja | katalog = cache metadata |
| Checksum per chunk + upload verification | CloudDrive punya | cloud/mod.rs sudah ada encrypt_chunk |

### 3. Differentiasi yang lepas dari kompetitor
**Tiering berbasis umur + batas tier per kategori** (gaming → max SSD; foto/dokumen →
boleh cloud) tidak ada di produk mana pun yang ada. Air Cloud Analyzer hanya
*melaporkan* file lama; StableBit hanya *menempatkan* per pola/folder. Kombinasi
"pindah otomatis + atasan per kategori + cloud sebagai tier terakhir" = fitur kita.

### 4. Batas yang tidak bisa dilompati tanpa driver
- **Satu drive letter yang benar-benar merged SSD+HDD+cloud** = butuh kernel FS
  (CoveFS) atau minimal FUSE-class (Dokan/WinFsp) → butuh instalasi driver terpisah.
  Alternatif kita: rclone mount per remote + **katalog** yang menyatukan tampilan di app.
- **Cloud→cloud tanpa lewat PC** mustahil tanpa API server-side; Air Explorer pun
  lewat PC (hanya DrivePool/CloudDrive yang bisa duplication lintas provider karena
  masing-masing cloud drive-nya device terpisah).

### 5. Yang JANGAN ditiru
- Auto-hapus duplikat tanpa konfirmasi (data loss).
- Scan/analisis yang butuh download file (metadata cukup; hash remote pakai hash yang
  provider exposing lewat rclone — GDrive/OneDrive punya md5; sebagian provider tidak).
- "1 product = 1 letter" tanpa batas tier — bikin user bingung file-nya di mana.

Sumber: [DrivePool features](https://stablebit.com/drivepool/features),
[CloudDrive features](https://stablebit.com/clouddrive/features),
[Scanner features](https://stablebit.com/scanner/features),
[Air comparative analysis](https://www.aircloudtools.com/comparative-analysis/),
[Air Explorer](https://www.airexplorer.net/en/),
[Air Live Drive](https://www.airlivedrive.com/en/),
[Air Cluster](https://www.aircluster.org/en/),
[Air Cloud Analyzer](https://www.aircloudtools.com/air-cloud-analyzer/).
