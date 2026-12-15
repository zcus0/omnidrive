#!/usr/bin/env bash
# Build a .dmg from the release binaries. Run on a macOS runner.
#
# Usage: build-dmg.sh <version> <payload-dir> <out-dir>
set -euo pipefail

VERSION="${1:?version}"
PAYLOAD="${2:?payload directory}"
OUT="${3:-dist}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$STAGE.dmg"' EXIT

APP="$STAGE/OmniDrive.app"
mkdir -p "$APP/Contents/MacOS"

cp "$PAYLOAD/omnidrive" "$PAYLOAD/omni" "$APP/Contents/MacOS/"
chmod 755 "$APP/Contents/MacOS/omnidrive" "$APP/Contents/MacOS/omni"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>OmniDrive</string>
  <key>CFBundleDisplayName</key><string>OmniDrive</string>
  <key>CFBundleIdentifier</key><string>tech.omnidrive.app</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>omnidrive</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
</dict>
</plist>
PLIST

printf 'APPL????' > "$APP/Contents/PkgInfo"

# Ad-hoc sign so Gatekeeper has something to check; a real Developer ID can be
# added later by exporting APPLE_IDENTITY and running codesign with it.
if [ -n "${APPLE_IDENTITY:-}" ]; then
  codesign --force --deep --options runtime --sign "$APPLE_IDENTITY" "$APP"
else
  codesign --force --deep --sign - "$APP"
fi

# A read-only DMG with the app and an Applications symlink, so the user can
# drag it in.
STAGE_ST="$STAGE/stage"
mkdir -p "$STAGE_ST"
cp -R "$APP" "$STAGE_ST/"
ln -sf /Applications "$STAGE_ST/Applications"

mkdir -p "$OUT"
hdiutil create \
  -volname "OmniDrive ${VERSION}" \
  -srcfolder "$STAGE_ST" \
  -ov -format UDZO \
  "$OUT/OmniDrive-${VERSION}-macos.dmg"

echo "built $OUT/OmniDrive-${VERSION}-macos.dmg"
