# BUILD STATUS — OmniDrive Desktop

Update terakhir: 2026-11-26 (sesi build di agent VM).
Urutan prioritas (koreksi user 15:48 WIB): **(1) build Linux di agent VM dulu — ini deliverable utama, (2) CI GitHub Actions untuk Windows+Linux, (3) script PC cuma cadangan nanti, BUKAN syarat/bloker.**

## Pembagian produk (klarifikasi user 15:44–15:48 WIB)
- **Desktop (Windows + Linux, installer) = APLIKASI UTAMA** — semua fitur penuh: Pool/DrivePool, CloudDrive, Scanner, Explorer, Cluster, Live Drive mount, Analyzer, Sync.
- **Web/Browser = BUKAN aplikasi utama** — cuma (1) panel CONFIG (pengaturan, lisensi, akun, remote config) dan (2) DEV VIEW (logs, status, diagnostics untuk tier Dev).
- Space prototype = console prototype untuk 2 fungsi web itu, bukan produk akhir.

## Status per jalur build

### 1. Linux di agent VM (PRIORITAS UTAMA — dikerjakan di VM ini)
| Langkah | Status | Bukti |
|---|---|---|
| node/npm/cargo di VM | ✅ | node v24.22.1, npm 10.9.4, cargo 1.100.0 |
| `npm install` (apps/desktop) | ✅ | selesai, node_modules terpasang |
| `npm run build` (UI dist) | ✅ | dist/assets/index-*.js 148.87 kB (gzip 48.32 kB), CSS 1.16 kB |
| Core Rust release binary | ✅ | `target/release/omnidrive` 525 KB (LTO+strip), cargo test 27/27 (v0.2) |
| System deps Tauri (WebKitGTK dll) | ✅ TERATASI di VM | Lihat kronologi blocker di bawah — akhirnya `pkg-config` membaca webkit2gtk-4.1 = 2.52.6, gdk-3.0 = 3.24.41 |
| `npm run tauri build -- --bundles deb,appimage` | ✅ **EXIT 0, SIGNED** | `OmniDrive_0.2.0_amd64.deb` **2,87 MiB** + `.deb.sig`, `OmniDrive_0.2.0_amd64.AppImage` **77,88 MiB** + `.AppImage.sig`, binary `omnidrive-desktop` 11 MB — di `apps/desktop/src-tauri/target/release/bundle/` dan disalin ke `release-assets/` |
| Signer keypair + updater feed | ✅ | Keypair dibuat DI VM (`~/.tauri/omnidrive.key`, private key TIDAK masuk repo/workspace), pubkey ditempel ke `tauri.conf.json` (backup `.bak`), `latest.json` terakit oleh `scripts/make-latest-json.sh` dengan signature asli AppImage |

**Kronologi blocker WebKitGTK di VM (dicoba beneran, bukan menyerah):**
1. Percobaan pertama tauri build gagal: `The system library gdk-3.0 required by crate gdk-sys was not found` — VM belum punya GTK/WebKit dev sama sekali (`pkg-config --exists webkit2gtk-4.1` → NOT FOUND).
2. `sudo` tersedia di VM. Tapi `sudo apt-get install -y libwebkit2gtk-4.1-dev ...` gagal (exit 100): `libzstd-dev : Depends: libzstd1 (= 1.5.5+dfsg2-2build1.1) but 1.5.5+dfsg2-2build1.1+hatch2 is to be installed — E: Unable to correct problems, you have held broken packages.` Semua paket dev (webkit/gtk/rsvg/appindicator) kejeglong di rantai yang sama; patchelf & libsoup-3.0-dev & javascriptcoregtk lolos dry-run.
3. Akar masalah: image VM memasang `libzstd1` versi custom `1.5.5+dfsg2-2build1.1+hatch2` (cuma ada di dpkg status, tidak di repo), sedangkan `libzstd-dev` Ubuntu menuntut versi exact tanpa `+hatch2`.
4. Workaround TANPA menyentuh runtime lib: download `libzstd-dev_1.5.5+dfsg2-2build1.1_amd64.deb`, repack dengan Depends dilonggarkan jadi `libzstd1 (>= 1.5.5+dfsg2-2build1.1)`, install pakai dpkg. Setelah itu dry-run apt LOLOS.
5. `sudo apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf` → **exit 0**, terverifikasi: `pkg-config --modversion webkit2gtk-4.1` = **2.52.6**, `gdk-3.0` = **3.24.41**.
   - Catatan: trik repack di atas spesifik image VM ini; VM hasil replace berikutnya mungkin perlu langkah yang sama (atau image-nya sudah bersih).

**Hasil tauri build Linux di VM:** _diisi dari run terakhir sesi ini — lihat bagian paling bawah file ini._

### 2. CI GitHub Actions (Windows + Linux)
- Workflow: `.github/workflows/release.yml` — **YAML tervalidasi** (python yaml parse OK, jobs: build + release).
- Trigger: push tag `v*` + `workflow_dispatch` manual.
- Matrix: `windows-latest` → Tauri build bundles `nsis,msi`; `ubuntu-latest` → bundles `deb,appimage` (CI menginstall `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf`).
- Job release: download artifacts → `scripts/make-latest-json.sh` merakit `latest.json` (format Tauri updater v2, per-platform signature+url) → GitHub Release berisi semua installer + .sig + latest.json.
- Secrets yang harus di-set di repo (JANGAN hardcode): `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- Status: workflow siap; belum pernah jalan karena repo GitHub belum di-push dari sesi ini.

### 3. Windows via PC user (CADANGAN — bukan syarat)
- Fleet SSH dari sesi background terblokir (egress), jadi build Windows tidak dijalankan dari sini.
- Script siap jalan: `scripts/build-installer-windows.ps1` — cek cargo/node, VS Build Tools (vswhere), WebView2 Runtime; generate signer keypair sekali di `%USERPROFILE%\.tauri\omnidrive.key`; **pubkey otomatis ditempel** ke `tauri.conf.json` (backup `.bak` dulu, placeholder saja yang diganti); build NSIS+MSI; list hasil + ukuran.
- **1 perintah di PC** (Windows PowerShell 5.1, Run as administrator, dari folder repo):
  ```powershell
  cd <folder-repo>\zcus-omnidrive; .\scripts\build-installer-windows.ps1
  ```

## Konfigurasi installer (apps/desktop/src-tauri/tauri.conf.json)
- `productName`: **OmniDrive**, versi 0.2.0, identifier `dev.zcus.omnidrive`
- Bundle targets: nsis, msi (Windows), deb, appimage (Linux), dmg (macOS bonus)
- Icon: `src-tauri/icons/` — icon.png 512×512 (dibuat via Python PIL: tumpukan disk pool biru + node cloud kuning) + 32/128/256 PNG + icon.ico. icon.icns (macOS) belum dibuat.
- Updater: endpoint GitHub Releases `latest.json`, `createUpdaterArtifacts: true`; pubkey SUDAH terpasang (keypair yang dibuat di agent VM, backup config di `tauri.conf.json.bak`).

## Hasil run terakhir (Linux VM) — 2026-11-26 16:03 WIB
- Run 1 (sebelum deps terpasang): GAGAL di `gdk-sys` — `Package gdk-3.0 was not found` (akar masalah libzstd di atas).
- Run 2 (setelah deps terpasang, sebelum ada signer key): compile + bundling SELESAI (`Finished 2 bundles`), tapi exit 1 di langkah artefak updater: `A public key has been found, but no private key. Make sure to set TAURI_SIGNING_PRIVATE_KEY`.
- Run 3 (dengan keypair VM + env signer): **TAURI_EXIT:0** — `Finished 2 bundles` + `Finished 2 updater signatures`:
  - `bundle/deb/OmniDrive_0.2.0_amd64.deb` — 2,87 MiB (+ `.sig` 432 B)
  - `bundle/appimage/OmniDrive_0.2.0_amd64.AppImage` — 77,88 MiB (+ `.sig` 440 B)
  - Binary aplikasi: `target/release/omnidrive-desktop` — 11 MB
  - Salinan rilis + feed update: folder `release-assets/` + `latest.json` di root repo (platform `linux-x86_64` → AppImage + signature valid dari keypair VM).
- Yang BELUM dibuktikan: menjalankan GUI-nya (VM headless, tidak ada display — binary tidak di-launch di sini), build Windows (CI / script PC cadangan), dan publish GitHub Release beneran (repo belum di-push).
- Catatan keypair: keypair signer saat ini dibuat di agent VM. Untuk rilis resmi, private key yang sama harus dimasukkan ke GitHub Secrets (`TAURI_SIGNING_PRIVATE_KEY` / `_PASSWORD`) supaya CI menandatangani dengan key yang sama — atau generate ulang sekali & ganti pubkey di `tauri.conf.json`, setelah itu jangan diganti lagi (ganti key = update dari versi lama tidak bisa diverifikasi).
