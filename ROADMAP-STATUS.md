# ROADMAP STATUS — v0.2 (jujur, per item)

## ✅ Selesai & ter-test (cargo test: 27/27 — 16 test v0.1 tetap lolos + 11 baru)
- **License:** Tier Free/Trial/Premium/Vip/Dev, tabel `features_for`/`limits_for` eksplisit, key `OMNI-…` HMAC-SHA256 (di atas SHA-256 std-only), `issue_key`/`verify_key`/`parse_key`, trial 14 hari + hash rantai anti-tamper + machine_id, FeatureGate (test: free ditolak enkripsi, dev lolos semua+logs, vip devices=5, key tamper ditolak, trial expired→Free). CLI: `license status|activate|trial-start|gen-key`. Detail & catatan Ed25519: LICENSE.md.
- **Logging (Dev):** logger file berotasi (max size, keep N), level filter, `read_recent_logs`/`export_logs` di-gate Dev (test: premium ditolak, dev lolos).
- **Mount asli via rclone:** `RcloneMountBackend` — spawn `rclone mount … --vfs-cache-mode full` sebagai proses terkelola (PID+state JSON), unmount (kill/taskkill), list_mounts, gate Free maks 1 mount, graceful tanpa rclone (test validasi argumen + missing-rclone, TANPA mount beneran di VM).
- **Daemon scheduler:** parser cron 5-field subset (`*`, angka, `*/n`, list, range), `is_due` UTC std-only (test beberapa ekspresi/waktu incl. dow Minggu=7), daemon tick 30s + anti dobel per menit, CLI `daemon [--once]` — smoke test jalan (termasuk job due yang beneran dieksekusi).
- **CLI lain:** `mount list|add|remove`, `logs [n]` (Dev-gated).

## ✅ Source lengkap & build web terverifikasi (bukan installer)
- **UI React desktop:** React+TS+Vite, CSS murni 1 file, tanpa UI-kit berat; 11 halaman (Overview, Explorer, Pools, Cluster, Mounts, Scanner, Analyzer, Sync, License, Settings/Updates, Dev Logs); invoke Tauri dengan fallback kosong di browser. `npm install` + `npm run build` JALAN di VM: JS 148,87 kB (gzip 48,32 kB), CSS 1,16 kB, dist total ±160 kB.
- **Tauri commands baru:** license_status, activate_license, list_logs (Dev gate), check_update.

## ⚠️ Source-only / stub jujur
- **Installer:** konfigurasi bundle lengkap (nsis/msi/deb/appimage/dmg) di tauri.conf.json, TAPI installer belum pernah dibuild — butuh mesin dev per-OS + WebKitGTK/MSVC; tidak diklaim jadi.
- **Auto-update:** endpoint + dialog + `createUpdaterArtifacts` dikonfigurasi, pubkey masih PLACEHOLDER dan `tauri-plugin-updater` belum diaktifkan → `check_update` mengembalikan `not_configured` secara jujur. Langkah aktivasi lengkap: UPDATE.md.
- **Mount:** mount beneran belum pernah dijalankan end-to-end (VM tanpa WinFsp/FUSE & tanpa remote cloud) — kode spawn/state/gate ter-test sebatas validasi & graceful-missing.
- **OAuth UI:** tetap lewat `rclone config`. **Remote control LAN:** masih fitur lisensi VIP di tabel, implementasi server-nya belum ada. **Prefetch/self-healing:** belum ada (dari v0.1). **SQLite:** mapping tetap JSON.
- **Harga tier:** kolom KEPUTUSAN USER — kosong, lihat LICENSE.md.

## Keputusan v0.2
- HMAC untuk key v0.2 (issuer tool), migrasi Ed25519 wajib sebelum produksi (LICENSE.md).
- tokio/rusqlite tetap tidak dipakai; release profile ringan: lto, codegen-units=1, strip, opt-level "s", panic abort (profile release saja).
