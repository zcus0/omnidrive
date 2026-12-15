#!/usr/bin/env bash
# Build a .deb from the release binaries. Run on a Debian/Ubuntu runner.
#
# Usage: build-deb.sh <version> <payload-dir> <out-dir>
set -euo pipefail

VERSION="${1:?version}"
PAYLOAD="${2:?payload directory}"
OUT="${3:-dist}"

ARCH="$(dpkg --print-architecture)"
NAME="omnidrive_${VERSION}_${ARCH}"
ROOT="$(mktemp -d)"
trap 'rm -rf "$ROOT"' EXIT

mkdir -p "$ROOT/DEBIAN" \
         "$ROOT/usr/bin" \
         "$ROOT/usr/lib/omnidrive" \
         "$ROOT/usr/share/applications" \
         "$ROOT/usr/share/icons/hicolor/256x256/apps" \
         "$ROOT/usr/share/doc/omnidrive"

# The binaries go in /usr/lib so /usr/bin can hold thin wrappers. That keeps
# them out of PATH collisions and lets the wrapper pass arguments through.
cp "$PAYLOAD/omnidrive" "$PAYLOAD/omni" "$ROOT/usr/lib/omnidrive/"
chmod 755 "$ROOT/usr/lib/omnidrive/omnidrive" "$ROOT/usr/lib/omnidrive/omni"

cat > "$ROOT/usr/bin/omnidrive" <<'WRAP'
#!/bin/sh
exec /usr/lib/omnidrive/omnidrive "$@"
WRAP
cat > "$ROOT/usr/bin/omni" <<'WRAP'
#!/bin/sh
exec /usr/lib/omnidrive/omni "$@"
WRAP
chmod 755 "$ROOT/usr/bin/omnidrive" "$ROOT/usr/bin/omni"

if [ -f "$PAYLOAD/README.md" ]; then
  cp "$PAYLOAD/README.md" "$ROOT/usr/share/doc/omnidrive/"
fi
if [ -f "$PAYLOAD/LICENSE.md" ]; then
  cp "$PAYLOAD/LICENSE.md" "$ROOT/usr/share/doc/omnidrive/copyright"
fi

# Desktop entry, so it appears in the application menu.
cat > "$ROOT/usr/share/applications/omnidrive.desktop" <<'DESK'
[Desktop Entry]
Type=Application
Name=OmniDrive
Comment=Drive pooling, cloud clusters, mounts, sync and disk health
Exec=omnidrive
Terminal=false
Categories=System;Utility;FileTools;
DESK

# Package metadata. fuse3 is needed to mount; it is listed as Recommends
# rather than Depends so the rest of the app works without it.
cat > "$ROOT/DEBIAN/control" <<CTRL
Package: omnidrive
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Maintainer: OmniDrive <noreply@github.com>
Homepage: https://github.com/zcus0/omnidrive
Depends: libc6, libxkbcommon0, libgl1 | libgl1-mesa-glx
Recommends: fuse3, smartmontools
Description: storage suite - pooling, cloud clusters, mounts, sync, disk health
 OmniDrive combines drive pooling, cloud clustering, cloud mounting, a
 dual-pane file manager, scheduled synchronisation, disk health monitoring
 and usage analysis into one native application.
 .
 DrivePool merges several disks into one volume with configurable duplication.
 Clusters combine several cloud accounts into one volume. Any backend can be
 mounted as a real filesystem through FUSE.
CTRL

# The description field must be followed by a control char for dpkg to accept it.
printf '\n' >> "$ROOT/DEBIAN/control"

# Build.
mkdir -p "$OUT"
dpkg-deb --build --root-owner-group "$ROOT" "$OUT/${NAME}.deb"
echo "built $OUT/${NAME}.deb"
