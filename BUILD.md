# BUILD — Zcus OmniDrive v0.1

## Core + CLI (semua OS, yang terverifikasi)
Syarat: Rust stable (rustup), tidak butuh library sistem lain.
```bash
cargo test  -p omnidrive-core     # 16 unit test
cargo build -p omnidrive-core --bin omnidrive --release
./target/release/omnidrive analyze <path>
./target/release/omnidrive sync run <src> <dst> mirror|backup|bidirectional
./target/release/omnidrive pool list <dir...>
./target/release/omnidrive scan <path> [/dev/device]
./target/release/omnidrive cluster info <dir1> [dir2...]
```
Terakhir diverifikasi di VM Linux agent (cargo 1.100): `cargo test` 16 passed / 0 failed, `cargo check` bersih, smoke test kelima subcommand CLI jalan.

## Runtime eksternal (opsional, graceful kalau tidak ada)
- **rclone** — untuk provider cloud beneran (40+). Konfigurasi remote & OAuth dilakukan oleh `rclone config`, BUKAN oleh OmniDrive. Tanpa rclone, RcloneProvider mengembalikan error yang jelas.
- **smartmontools (`smartctl`)** — untuk SMART disk fisik. Tanpa itu, `read_smart` mengembalikan `raw_available:false`, bukan crash. Di Linux/macOS biasanya perlu sudo untuk akses device.
- **WinFsp (Windows) / FUSE3 (Linux) / macFUSE atau FUSE-T (macOS)** — HANYA untuk mount Live Drive. Di v0.1 mount masih stub (lihat ROADMAP-STATUS.md), jadi ini belum wajib.

## Desktop (Tauri v2) — build di mesin dev, BUKAN di VM agent
VM agent tidak punya WebKitGTK & toolchain GUI, jadi `apps/desktop/src-tauri` sengaja di-`exclude` dari workspace core agar `cargo test` core tetap jalan di mana saja.
Di mesin dev:
- Windows: Rust + MSVC Build Tools + WebView2 (bawaan Win11)
- macOS: Rust + Xcode Command Line Tools
- Linux: Rust + `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`
```bash
cd apps/desktop && npm create tauri-app@latest -- --template react-ts # UI belum dibuat; src-tauri sudah ada, sesuaikan frontendDist
cd src-tauri && cargo build   # command: pool_list, sync_run, analyze_path
```
Catatan: `tauri.conf.json` menunjuk `frontendDist: ../dist` — folder UI React belum dibuat di v0.1, jadi build desktop penuh baru bisa setelah UI dibuat. Kode Rust command-nya sudah lengkap.

## v0.2 additions
```bash
cargo test -p omnidrive-core            # v0.2: 27 test (16 v0.1 + 11 baru)
cargo check -p omnidrive-core
./target/debug/omnidrive license status|trial-start|activate <key>|gen-key <TIER> <days>
./target/debug/omnidrive daemon --once [--jobs=<path-to-jobs.json>]
./target/debug/omnidrive mount list
cd apps/desktop && npm install && npm run build   # terverifikasi di VM: dist 160 kB
```
Syarat runtime v0.2: **rclone** (mount & provider cloud; Windows juga **WinFsp**, Linux **FUSE3/fusermount3**, macOS macFUSE/FUSE-T), smartmontools untuk SMART.

### Bundle installer (di mesin dev per-OS, TIDAK di VM agent)
```bash
cd apps/desktop && npm install
npx tauri build            # Windows: .msi + NSIS .exe | Linux: .deb + .AppImage | macOS: .dmg
```
Installer hanya bisa dibuat di OS targetnya (NSIS/MSI di Windows, deb/AppImage di Linux). VM agent tidak punya toolchain GUI/WebKitGTK, jadi bundle installer TIDAK diverifikasi di sini — yang terverifikasi: core/CLI test + build UI web (`npm run build`).
