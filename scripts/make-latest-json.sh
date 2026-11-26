#!/usr/bin/env bash
# Pakai: make-latest-json.sh <version> <download_base_url> <assets_dir> <out_file>
# Cari .sig + installer per platform, rakit latest.json format Tauri updater v2.
set -euo pipefail
VERSION="${1:?version}"; BASE="${2:?base url}"; DIR="${3:?assets dir}"; OUT="${4:-latest.json}"
python3 - "$VERSION" "$BASE" "$DIR" "$OUT" <<'PY'
import json, sys, os, glob, urllib.parse
version, base, d, out = sys.argv[1:5]
def find(pats):
    for p in pats:
        m = sorted(glob.glob(os.path.join(d, "**", p), recursive=True))
        if m: return m[0]
    return None
def entry(installer, sig):
    if not installer: return None
    sigtxt = ""
    if sig and os.path.exists(sig): sigtxt = open(sig).read().strip()
    return {"signature": sigtxt, "url": base + "/" + urllib.parse.quote(os.path.basename(installer))}
win = find(["*.exe"]); win_sig = (win + ".sig") if win else None
lin = find(["*.AppImage"]); lin_sig = (lin + ".sig") if lin else None
platforms = {}
if win: platforms["windows-x86_64"] = entry(win, win_sig)
if lin: platforms["linux-x86_64"] = entry(lin, lin_sig)
data = {"version": version, "notes": f"OmniDrive {version}", "pub_date": "", "platforms": platforms}
import datetime; data["pub_date"] = datetime.datetime.utcnow().strftime("%Y-%m-%dT%H:%M:%SZ")
json.dump(data, open(out, "w"), indent=2)
print(f"latest.json: {list(platforms)} -> {out}")
PY
