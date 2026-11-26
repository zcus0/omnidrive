# PRICING PROPOSAL — Zcus OmniDrive (draft, menunggu keputusan user)

Harga di LICENSE.md sengaja kosong sampai user memilih. Proposal ini dari harga
referensi yang sudah diverifikasi, bukan karangan.

## Harga referensi (dicek 2026-11-26)

StableBit — one-time, 1 machine, semua update future termasuk:
- Scanner $29.95, DrivePool $29.95, CloudDrive $39.95
- Bundle ketiganya: **$59.95** (one-time)

Air Tools — per produk:
- Air Explorer: $21/tahun atau $42 lifetime
- Air Live Drive: $17/tahun atau $25 lifetime
- Air Cluster: $17/tahun atau $36 lifetime
- Air Cloud Analyzer: $17/tahun atau $25 lifetime
- Total lifetime keempatnya: **$128**

Total tumpukan referensi kalau beli semua: $59.95 + $128 = **~$188 lifetime**.
OmniDrive menggantikan ketujuhnya dalam 1 aplikasi — jadi harga di bawah $188
masih masuk akal sebagai "lebih murah dari beli semua".

## Opsi yang diusulkan (pilih 1)

### Opsi A — Lifetime ala StableBit (rekomendasi)
- Premium: **$49 lifetime**, 2 device
- VIP: **$89 lifetime**, 5 device
- Free tetap gratis, Trial 14 hari rasa Premium, Dev internal (tidak dijual)
- Alasan: model paling sederhana, sesuai referensi StableBit, tanpa tagihan
  tahunan yang bikin user kabur. OmniDrive $49 < bundle StableBit $59.95 saja.

### Opsi B — Tahunan ala Air + upgrade lifetime
- Premium: **$19/tahun**, VIP: **$39/tahun**
- Upgrade lifetime kapan saja: Premium $49, VIP $89
- Alasan: harga masuk paling rendah, cocok kalau mau recurring revenue.
  Kelemahan: user harus ingat renew tiap tahun.

### Opsi C — Harga lokal (Rupiah)
- Premium: **Rp299rb lifetime**, VIP: **Rp549rb lifetime**
- Alasan: paling ramah buat pasar Indonesia. Kelemahan: kalau dijual global,
  harga Rupiah terlihat murah dibanding $49/$89 — bisa beda harga per region.

## Yang tidak berubah apa pun opsinya
- Free: 1 akun/provider, 2 transfer, 1 pool, 1 mount, Analyzer read-only
- Trial: 14 hari rasa Premium, lalu turun ke Free
- Dev: full access + logs, internal saja

## Langkah setelah user memilih
1. Tulis harga ke LICENSE.md + tab License di console
2. Generator key (`omnidrive license gen-key`) sudah siap — harga tidak
   mengubah format key, hanya catatan penjualan
3. Build installer pertama di PC user (script sudah siap):
   - Windows: `scripts/build-installer-windows.ps1` (PowerShell 5.1, Run as admin)
   - Linux: `bash scripts/build-installer-linux.sh`
   - Script cek prasyarat, generate Tauri signer keypair sekali saja
     (disimpan di ~/.tauri/omnidrive.key, TIDAK masuk repo), lalu build
     NSIS/MSI (Windows) atau deb/AppImage (Linux) + file .sig updater

## KEPUTUSAN (2026-11-26 15:40 WIB)
User memilih **Opsi C — Lokal**: Premium Rp299rb lifetime, VIP Rp549rb lifetime.
Sudah diterapkan ke LICENSE.md. Opsi A/B tidak dipakai.
