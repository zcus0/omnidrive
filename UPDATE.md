# UPDATE — Installer & Auto-Update (Windows + Linux)

## Konfigurasi yang sudah ada (v0.2)
- `tauri.conf.json`: bundle aktif — Windows `nsis` + `msi`, Linux `deb` + `appimage`,
  macOS `dmg` (bonus); `createUpdaterArtifacts: true`; plugin updater menunjuk
  `https://github.com/zcus0/omnidrive/releases/latest/download/latest.json`,
  dialog update aktif, Windows installMode passive.
- ⚠️ `pubkey` di config masih **PLACEHOLDER**. Auto-update TIDAK akan jalan
  sampai diganti keypair asli (langkah 1). Command `check_update` di app
  mengembalikan status `not_configured` secara jujur selama placeholder.

## Alur rilis (per versi)
1. Generate keypair signer (sekali saja, simpan private key AMAN di luar repo):
   `npm run tauri signer generate -- -w ~/.tauri/omnidrive.key`
   → tempel public key hasilnya ke `plugins.updater.pubkey` di tauri.conf.json,
   dan tambahkan dependensi `tauri-plugin-updater = "2"` di src-tauri (lihat
   komentar di `apps/desktop/src-tauri/Cargo.toml`), daftarkan plugin di main.rs.
2. Naikkan versi di 4 tempat: `Cargo.toml` core, `apps/desktop/package.json`,
   `apps/desktop/src-tauri/Cargo.toml`, `tauri.conf.json`.
3. Build installer per OS (BUILD.md): Windows menghasilkan .msi/.exe + file
   updater `.sig`; Linux .deb/.AppImage + `.sig`.
4. Upload ke GitHub Releases repo `zcus0/omnidrive`: semua installer +
   file `.sig` + `latest.json` (dibuat Tauri saat build dengan updater artifacts;
   berisi versi, URL unduhan per platform, dan signature).
5. App yang terpasang: cek otomatis tiap startup (dialog updater) + manual
   lewat Settings / Updates → download → **verifikasi signature** terhadap
   pubkey → install → restart. VIP/Dev: channel priority/beta = arahkan
   endpoint mereka ke rilis pre-release (konfigurasi channel per tier adalah
   pekerjaan rilis, belum di-hardcode di v0.2).
