#!/usr/bin/env bash
# Downloads the optional tools that are bundled into the installer so end users
# never have to install anything themselves.
#
#   - rclone      (MIT)      -> cloud providers (Google Drive, OneDrive, S3, ...)
#   - smartmontools (GPLv2)  -> SMART data for the Scanner page
#
# Usage:
#   scripts/fetch-optional-tools.sh            # Linux / macOS
#   scripts/fetch-optional-tools.sh --force
set -euo pipefail

FORCE=0
[ "${1:-}" = "--force" ] && FORCE=1

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tools_dir="${repo_root}/apps/desktop/src-tauri/resources/tools"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

mkdir -p "${tools_dir}"

# ------------------------------------------------------------------- rclone
rclone_version="v1.76.0"
if [ ! -x "${tools_dir}/rclone/rclone" ] || [ "${FORCE}" = "1" ]; then
  echo "Downloading rclone ${rclone_version} ..."
  base="https://downloads.rclone.org/${rclone_version}"
  zip_name="rclone-${rclone_version}-$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/')"
  curl -fsSL -o "${work}/rclone.zip" "${base}/${zip_name}.zip"
  if curl -fsSL -o "${work}/sums" "${base}/SHA256SUMS"; then
    expected="$(grep "${zip_name}.zip" "${work}/sums" | awk '{print $1}')"
    actual="$(sha256sum "${work}/rclone.zip" | awk '{print $1}')"
    [ -n "${expected}" ] && [ "${expected}" = "${actual}" ] || { echo "rclone checksum mismatch"; exit 1; }
    echo "  checksum OK"
  fi
  unzip -q "${work}/rclone.zip" -d "${work}/rclone"
  mkdir -p "${tools_dir}/rclone"
  cp "$(find "${work}/rclone" -name rclone -type f | head -1)" "${tools_dir}/rclone/rclone"
  chmod +x "${tools_dir}/rclone/rclone"
  echo "  -> ${tools_dir}/rclone/rclone"
else
  echo "rclone already bundled (use --force to refresh)"
fi

# ------------------------------------------------------------ smartmontools
smart_version="7.5"
if [ ! -x "${tools_dir}/smartmontools/smartctl" ] || [ "${FORCE}" = "1" ]; then
  echo "Downloading smartmontools ${smart_version} ..."
  url="https://github.com/smartmontools/smartmontools/releases/download/RELEASE_7_5/smartmontools-${smart_version}.win32-setup.exe"
  curl -fsSL -o "${work}/smt.exe" "${url}"
  mkdir -p "${tools_dir}/smartmontools"
  # The Windows installer is an NSIS package: extract smartctl.exe from it.
  if command -v 7z >/dev/null 2>&1; then
    7z e "${work}/smt.exe" "bin/smartctl.exe" "-o${work}/smt" -y >/dev/null
    cp "${work}/smt/smartctl.exe" "${tools_dir}/smartmontools/smartctl.exe"
  else
    echo "  7z not found — install p7zip to extract smartctl.exe from the smartmontools installer"
    exit 1
  fi
  echo "  -> ${tools_dir}/smartmontools/smartctl.exe"
else
  echo "smartmontools already bundled (use --force to refresh)"
fi

echo ""
echo "Tools ready. They are bundled into the installer and picked up by the app automatically."
