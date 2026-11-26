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
