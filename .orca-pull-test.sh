#!/usr/bin/env bash
# Skenario StableBit-like: pool 2 disk -> disk1 dicabut -> disk2 tetap normal.
set -u
cd /g/Project/omnidrive
CLI=./target/debug/omnidrive.exe
RCLONE=./apps/desktop/src-tauri/resources/tools/rclone/rclone.exe
CONF="C:/Users/Zcus/.omnidrive/rclone.conf"
BASE="/c/Users/Zcus/AppData/Local/Temp/omni-pull"
LETTER="T:"

rm -rf "$BASE" /tmp/omni-pull
mkdir -p "$BASE/d1" "$BASE/d2"

echo "== 1. buat pool 2 disk"
POOL=$($CLI pool create "Pull Test" "C:/Users/Zcus/AppData/Local/Temp/omni-pull/d1" "C:/Users/Zcus/AppData/Local/Temp/omni-pull/d2" | head -1 | cut -d" " -f3)
echo "   pool id: $POOL"

# file milik disk1 saja
mkdir -p "$BASE/d1/OmniPool/$POOL/Folder" "$BASE/d2/OmniPool/$POOL/Folder"
printf 'file milik disk 1' > "$BASE/d1/OmniPool/$POOL/Folder/only-on-d1.txt"
printf 'file milik disk 2' > "$BASE/d2/OmniPool/$POOL/Folder/only-on-d2.txt"
printf 'file bersama' > "$BASE/d2/OmniPool/$POOL/shared.txt"

echo "== 2. mount filesystem gabungan ke $LETTER"
$CLI merge "$POOL" | head -2
$CLI drive mount-pool "$POOL" "${LETTER%:}" | head -2
sleep 3
echo "   isi drive gabungan:"; ls "${LETTER}/" 2>&1 | head -4
echo "   isi Folder:"; ls "${LETTER}/Folder/" 2>&1 | head -4

echo "== 3. CABUT disk1 (foldernya dihapus = disk dicabut dari mesin)"
mv "$BASE/d1" "$BASE/d1-unplugged"
sleep 2
echo "   file index pool (file disk1 masih di disknya, cuma tidak terjangkau):"
$CLI pool verify "$POOL" | head -2

echo "== 4. mount diperbarui -> hanya disk yang terjangkau yang dipakai"
$CLI drive mount-pool "$POOL" "${LETTER%:}" | head -2
sleep 3
echo "   isi drive gabungan setelah disk1 dicabut:"
ls "${LETTER}/" 2>&1 | head -4
echo "   isi Folder (file disk2 harus tetap ada, file disk1 hilang):"
ls "${LETTER}/Folder/" 2>&1 | head -4
echo "   file disk2 masih utuh?"; cat "${LETTER}/Folder/only-on-d2.txt" 2>&1; echo

echo "== 5. tulis file baru saat disk1 dicabut (harus tetap normal)"
printf 'ditulis saat disk1 dicabut' > "${LETTER}/Folder/tulis.txt" 2>&1
sleep 1
ls "${LETTER}/Folder/" 2>&1 | head -4

echo "== 6. pasang lagi disk1 -> file-nya kembali"
mv "$BASE/d1-unplugged" "$BASE/d1"
$CLI drive mount-pool "$POOL" "${LETTER%:}" | head -2
sleep 3
echo "   isi Folder setelah disk1 dipasang lagi:"
ls "${LETTER}/Folder/" 2>&1 | head -5

echo "== 7. bersihkan"
$CLI drive unmount "${LETTER%:}" >/dev/null 2>&1
rm -rf "$BASE" /tmp/omni-pull
node -e "
const fs=require('fs');const p='C:/Users/Zcus/.omnidrive/pools.json';const j=JSON.parse(fs.readFileSync(p,'utf8'));
j.pools=j.pools.filter(x=>!x.name.startsWith('Pull Test'));fs.writeFileSync(p,JSON.stringify(j,null,2));console.log('pool uji dihapus');
"
