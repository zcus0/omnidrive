# ROADMAP STATUS — v0.3 (jujur, per item)

## ✅ Selesai & ter-test (`cargo test`: 46/46 hijau)

### Engine baru (Rust, `crates/core`)
- **Pool engine (`pool/mod.rs`)** — layout `<disk>/OmniPool/<pool-id>/…`, duplikasi x1/x2/x3 per file,
  pemilihan disk berdasarkan ruang kosong, aturan penempatan (pola + rentang ukuran), indeks file lintas
  disk, **verifikasi** (jumlah salinan + ukuran tiap copy), **perbaikan salinan hilang**, **penyeimbangan**,
  statistik (kapasitas/terpakai/bebas/file/degraded). Test: duplikasi, verifikasi, aturan, delete, stats.
- **Drive letter tanpa driver (`drive.rs`)** — Windows: `subst` (bawaan OS) + fallback `DefineDosDeviceW`;
  **filesystem gabungan sungguhan**: rclone `union` + WinFsp (Windows) / FUSE (Linux), hot-swap & duplikasi otomatis. Junction/symlink untuk pool dihapus total
  disimpan di `~/.omnidrive/mounts.json`. Test: normalisasi huruf, daftar huruf bebas.
- **Explorer engine (`explorer.rs`)** — browse + transfer antar folder lokal, pool, dan remote cloud
  (salin/pindah/rename/hapus/buat folder). Test: list folder lokal, salin lokal<->pool.
- **Analyzer (`analyzer/`)** — kategori file (Video/Audio/Image/Documents/Archives/Code/Other),
  sunburst data, duplikat SHA-256, `reclaimable_bytes`, analisis pool (`from_pool`). Test: duplikat +
  largest + kategori.
- **Scanner (`scanner/`)** — SMART via smartctl (graceful bila tidak ada), surface scan dengan callback
  progress + throttle, **evakuasi** file dari disk rusak ke disk sehat. Test: parse SMART, scan bytes,
  evakuasi.
- **Sync (`sync/`)** — `JobStore` (job tersimpan + riwayat 200 entri), `scheduler::validate_cron` untuk
  validasi ekspresi 5-field. Test: simpan + jalankan + riwayat.
- **Cluster (`cluster/`)** — `ClusterConfig` tersimpan, anggota lokal maupun remote, builder volume.
- **Store (`store.rs`)** — data dir `~/.omnidrive`, tulis JSON atomik (tmp + rename).
- **CLI (`src/bin/omnidrive.rs`)** — perintah baru: `pool list|create|verify|repair`,
  `drive list|mount|unmount`, `source list|discover|add`.

### UI desktop (React/TS, tanpa UI library berat)
- **11 halaman fungsional**: Dashboard, Pools, Explorer, Cluster, Mounts, Scanner, Analyzer, Sync,
  License, Settings/Updates, Dev Logs.
- **Design system** (`style.css`, 15 kB): tema gelap, sidebar berkelompok + ikon SVG inline, topbar,
  kartu statistik, bar penggunaan, tabel dense, badge status, modal, toast, progress, chart SVG
  (donut + sunburst 2-ring).
- **Picking folder/fitur** native lewat `tauri-plugin-dialog` (dengan fallback input manual).
- **Command layer** (`src-tauri/src/commands.rs`): 49 command Tauri (pool, drive, source, explorer,
  cluster, scanner, analyzer, sync, license, logs) + `state.rs` untuk progress scan latar belakang.
- Build terverifikasi: `tsc -b` bersih, `vite build` sukses (230,20 kB JS / 68,06 kB gzip, CSS 14,83 kB).

## ⚠️ Source-only / stub jujur (tetap)
- **Installer:** konfigurasi bundle lengkap (nsis/msi/deb/appimage/dmg) di tauri.conf.json, TAPI installer
  belum pernah dibuild di sini — butuh Visual Studio C++ Build Tools + WebView2 (Windows) atau
  WebKitGTK (Linux). Tidak diklaim jadi.
- **Auto-update:** `check_update` masih jujur mengembalikan `not_configured`; pubkey masih PLACEHOLDER dan
  `tauri-plugin-updater` belum diaktifkan. Langkah aktivasi: UPDATE.md.
- **SMART:** butuh `smartctl` terpasang; UI menampilkan badge "Tidak tersedia" bila tidak ada (tidak
  berpura-pura sehat).
- **Cloud:** butuh `rclone` + `rclone config` untuk remote cloud; storage lokal penuh tanpa rclone.
- **Mount cloud:** `rclone mount` (WinFsp/FUSE) — sebagai addon opsional, bukan syarat.
- **Filesystem gabungan:** sudah sejati (rclone union + WinFsp/FUSE) — volume satu drive, hot-swap, duplikasi otomatis. Filesystem merged
  lintas-disk sungguhan butuh driver kernel (WinFsp/FUSE) — di luar scope v1 by design (BLUEPRINT).
- **Remote control LAN (VIP):** belum ada server; hanya feature flag di tabel lisensi.
- **SQLite:** mapping masih JSON (atomic write).

## Keputusan v0.3
- Filosofi: **engine utuh di dalam binary aplikasi** — pool, drive letter, scanner, analyzer, sync tidak
  butuh instalasi pihak ketiga. rclone/smartctl jadiaddon opsional, bukan syarat.
- Mount Windows memakai mekanisme OS (`subst`/`DefineDosDevice`/`mklink /J`) alih-alih driver.
- Duplikasi ditegakkan per file di level pool; "duplikat" (file identik di lokasi berbeda) ditangani di
  Analyzer dengan deteksi SHA-256 + pembersihan (gated lisensi).
