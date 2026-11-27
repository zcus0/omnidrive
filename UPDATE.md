# UPDATE — Installer & Auto-Update (Windows + Linux)

Auto-update sudah **aktif dan tersambung** sejak v0.3.1:

- `tauri-plugin-updater` + `tauri-plugin-process` terpasang di `src-tauri`
  (lihat `Cargo.toml` dan `main.rs`).
- Public key signer yang asli sudah di `tauri.conf.json` → `plugins.updater.pubkey`.
- UI: halaman **Settings → Pembaruan aplikasi** — "Periksa pembaruan" →
  "Unduh & pasang" (dengan progress) → "Mulai ulang sekarang".
  Signature tiap artefak diverifikasi dengan public key; bila tidak cocok,
  pembaruan ditolak.
- Endpoint: `https://github.com/zcus0/omnidrive/releases/latest/download/latest.json`
  (dibuat otomatis oleh workflow release).

## Private key — PENTING

Lokasi di mesin ini: `C:\Users\Zcus\.omnidrive\keys\omnidrive.key`
(password kosong). **Jangan commit** (`.gitignore` sudah menutup `*.key`).

Untuk rilis dari CI, isi dua GitHub Secret di repo `zcus0/omnidrive`:

```
TAURI_SIGNING_PRIVATE_KEY          = isi file omnidrive.key (atau path-nya)
TAURI_SIGNING_PRIVATE_KEY_PASSWORD = (kosong bila key tanpa password)
```

Bila private key hilang, generate keypair baru dan ganti `pubkey` di
`tauri.conf.json` — pembaruan lama tetap jalan, hanya artefak baru yang harus
ditandatangani dengan kunci baru.

## Alur rilis (per versi)

1. Naikkan versi di 4 tempat: `crates/core/Cargo.toml`,
   `apps/desktop/package.json`, `apps/desktop/src-tauri/Cargo.toml`,
   `apps/desktop/src-tauri/tauri.conf.json`.
2. Push tag `v<versi>` (mis. `v0.3.2`) → workflow `release.yml` berjalan:
   - mengunduh rclone + smartmontools ke `resources/tools/`
     (`scripts/fetch-optional-tools.*`) — **wajib**, installer CI tidak akan
     membundel tool tanpa langkah ini;
   - build NSIS/MSI (Windows) + deb/AppImage (Linux) + `.sig`;
   - merakit `latest.json` (`scripts/make-latest-json.sh`);
   - membuat GitHub Release berisi semua installer + `.sig` + `latest.json`.
3. App yang terpasang: cek manual lewat Settings, atau tunggu pemeriksaan
   berkala. Unduhan diverifikasi → dipasang di atas versi lama → restart.
   Data pengguna (`~/.omnidrive`: pool, mount, remote cloud, job sync) tidak
   disentuh karena berada di luar folder instalasi.

## Rilis manual dari mesin ini (tanpa CI)

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "$env:USERPROFILE\.omnidrive\keys\omnidrive.key" -Raw
pwsh -File scripts\fetch-optional-tools.ps1
cd apps/desktop; npm run tauri build -- --bundles nsis
# upload OmniDrive_*.exe + OmniDrive_*.exe.sig + latest.json ke GitHub Release
bash scripts/make-latest-json.sh <versi> "https://github.com/zcus0/omnidrive/releases/download/v<versi>" release-assets latest.json
```
