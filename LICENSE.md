# LICENSE — Tier Zcus OmniDrive v0.2

Harga (KEPUTUSAN USER 2026-11-26, Opsi C — Lokal, lifetime sekali bayar):
- **Free:** Rp0
- **Trial:** Rp0, 14 hari rasa Premium
- **Premium:** **Rp299.000 lifetime**, 2 device
- **VIP:** **Rp549.000 lifetime**, 5 device
- **Dev:** internal, tidak dijual

| Fitur / Limit | Free | Trial (14 hari) | Premium | VIP | Dev |
|---|---|---|---|---|---|
| Akun per provider | 1 | Unlimited | Unlimited | Unlimited | Unlimited |
| Transfer simultan | 2 | Unlimited | Unlimited | Unlimited | Unlimited |
| Pool lokal | 1 | Unlimited | Unlimited | Unlimited | Unlimited |
| Cluster | 1 (maks 3 akun) | Unlimited | Unlimited | Unlimited multi-cluster | Unlimited |
| Mount aktif | 1 | Unlimited | Unlimited | Unlimited | Unlimited |
| Device per lisensi | 1 | 2 | 2 | **5** | Unlimited |
| Analyzer | Read-only | Penuh | Penuh | Penuh | Penuh |
| Enkripsi CloudDrive | ✗ | ✓ | ✓ | ✓ | ✓ |
| Scheduler / daemon | ✗ | ✓ | ✓ | ✓ | ✓ |
| Sync penuh | ✗ (dasar) | ✓ | ✓ | ✓ | ✓ |
| Hybrid pool (lokal+cloud) | ✗ | ✗ | ✗ | ✓ | ✓ |
| Remote control LAN | ✗ | ✗ | ✗ | ✓ | ✓ |
| Channel update | Stable | Stable | Stable | **Priority / beta (early access)** | Priority + internal |
| **Logs penuh, log export, diagnostics** | ✗ | ✗ | ✗ | ✗ | **✓ (khusus Dev)** |

Tabel ini adalah implementasi, bukan janji marketing: sumber kebenarannya
`crates/core/src/license/mod.rs` → `features_for(tier)` & `limits_for(tier)`,
diuji unit test (Free ditolak enkripsi, VIP device=5, Dev lolos logs, dll).

## Trial
- 14 hari rasa Premium sejak first-run (`trial-start` / otomatis dicatat app).
- State `~/.omnidrive/trial.json`: `first_run_unix` + `machine_id` + hash rantai
  anti-tamper sederhana (SHA-256 dari first_run+machine_id). Expired → turun Free.
- Jujur: anti-tamper lokal bisa diakali user teknis yang menghapus file state.
  Trial yang keras butuh validasi server — belum ada di v0.2.

## Format & keamanan key
`OMNI-<TIER>-<expiry_unix>-<device_limit>-<sig>`, sig = HMAC-SHA256 (issuer secret).
- `omnidrive license gen-key <TIER> <days>` adalah **tool issuer/dev saja**.
- ⚠️ HMAC itu simetris: secret ikut di client = bisa diekstrak. Ini mekanisme v0.2.
- **Produksi final WAJIB migrasi ke Ed25519 asimetris**: issuer tanda tangan
  dengan *private key* yang tidak pernah meninggalkan server/dev issuer,
  client hanya memverifikasi dengan *public key*. Alasannya persis di atas:
  public key yang bocor tidak bisa dipakai memalsukan lisensi, private key bisa.
