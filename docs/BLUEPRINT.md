# Blueprint — lihat README.md untuk ringkasan
Detail mapping, risiko, dan alternatif stack (Electron vs Tauri vs .NET MAUI) ada di Space prototype.
Keputusan kunci:
1. File-level pooling, BUKAN kernel block driver di v1 — kernel driver Windows-only = bunuh cross-platform & butuh signing.
2. Pakai rclone sebagai provider layer — 40+ provider gratis, teruji; fokus kita di pool/mount/scanner/analyzer.
3. Mount pakai FUSE-family di semua OS — 1 abstraksi, 3 backend.
