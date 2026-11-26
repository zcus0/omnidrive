#!/usr/bin/env bash
# Zcus OmniDrive — build installer Linux (zcus6 / Ubuntu / Debian)
# Satu perintah: bash scripts/build-installer-linux.sh
# Syarat: cargo, node/npm, libwebkit2gtk-4.1-dev, libayatana-appindicator3-dev, librsvg2-dev, fuse3, smartmontools, rclone
set -euo pipefail
cd "$(dirname "$0")/.."
echo "== OmniDrive Linux installer build =="
command -v cargo >/dev/null || { echo "cargo tidak ditemukan — install Rust via rustup dulu"; exit 1; }
command -v node >/dev/null || { echo "node tidak ditemukan — install Node.js LTS dulu"; exit 1; }
KEY_PATH="$HOME/.tauri/omnidrive.key"
if [ ! -f "$KEY_PATH" ]; then
  echo "Generate Tauri signer keypair baru di $KEY_PATH ..."
  (cd apps/desktop && npm run tauri signer generate -- -w "$KEY_PATH")
  echo "SIMPAN file .key itu aman + backup. Tempel public key ke plugins.updater.pubkey di tauri.conf.json (UPDATE.md langkah 1)."
else
  echo "Signer key sudah ada: $KEY_PATH (dipakai ulang)"
fi
(cd apps/desktop && npm install && npm run build && npm run tauri build)
echo "== SELESAI. Installer di apps/desktop/src-tauri/target/release/bundle/ =="
find apps/desktop/src-tauri/target/release/bundle -type f \( -name '*.deb' -o -name '*.AppImage' -o -name '*.sig' \) -exec ls -lh {} \;
