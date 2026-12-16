# OmniDrive

**Satu aplikasi untuk tujuh alat penyimpanan.** Gabung banyak disk jadi satu
drive, gabung banyak akun cloud jadi satu volume, mount cloud sebagai drive
biasa, kelola file dua panel, sinkronisasi terjadwal, pantau kesehatan disk, dan
analisis pemakaian ruang — semuanya dalam satu program native Rust.

Tanpa web view. Tanpa npm. Tanpa JavaScript. **8.5 MB, mulai dalam 23 ms.**

[![CI](https://github.com/zcus0/omnidrive/actions/workflows/ci.yml/badge.svg)](https://github.com/zcus0/omnidrive/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/rust-1.82%2B-orange)
![Tests](https://img.shields.io/badge/tests-416%20passing-brightgreen)
![Warnings](https://img.shields.io/badge/warnings-0-brightgreen)
![License](https://img.shields.io/badge/license-MIT-blue)

---

## Daftar isi

- [Tangkapan layar](#tangkapan-layar)
- [Fitur](#fitur)
- [Backend yang didukung](#backend-yang-didukung)
- [Pasang](#pasang)
- [CLI](#cli)
- [Arsitektur](#arsitektur)
- [Keamanan data](#keamanan-data)
- [Kredensial](#kredensial)

---

## Tangkapan layar

Semua diambil dari aplikasi yang berjalan (1440×900), bukan mockup.

### Dashboard
Satu layar untuk kapasitas, aktivitas, dan hal yang perlu perhatian.

![Dashboard](docs/screenshots/dashboard.png)

### Drive pool — setara StableBit DrivePool
Banyak disk jadi satu volume. Salinan x1/x2/x3, aturan penempatan, kuota per
disk, verifikasi, perbaikan, penyeimbangan.

![Drive pool](docs/screenshots/pools.png)

### Cloud cluster — setara Air Cluster
Tiga akun gratis 15 GB berperilaku seperti satu drive 45 GB. Salinan disebar ke
akun **berbeda**.

![Cloud cluster](docs/screenshots/cluster.png)

### Explorer — setara Air Explorer
Dua panel, backend apa pun di tiap sisi. Salin dan pindah dengan verifikasi.

![Explorer](docs/screenshots/explorer.png)

### Mounts — setara Air Live Drive
Folder cloud jadi drive sungguhan lewat FUSE. Buka file di program apa pun,
simpan, dan perubahan langsung ke cloud.

![Mounts](docs/screenshots/mounts.png)

### Analyzer — setara Air Cloud Analyzer
Apa yang memakai ruang, dan apa yang duplikat. Hanya metadata — tidak ada file
yang diunduh.

![Analyzer](docs/screenshots/analyze.png)

### Sync — sinkronisasi terjadwal
Copy / mirror / dua arah / inkremental / backup, dengan cron, dry-run, dan
riwayat.

![Sync](docs/screenshots/sync.png)

### Disk health — setara StableBit Scanner
SMART untuk ATA dan NVMe, surface scan yang bisa dilanjutkan, suhu, dan vonis
yang bilang "tidak diketahui" daripada "sehat".

![Disk health](docs/screenshots/health.png)

### Drives
Semua backend yang sudah ditambahkan, sebagai kartu.

![Drives](docs/screenshots/drives.png)

### Settings
Tema, transfer, cache, mount, analyzer, scanner, log.

![Settings](docs/screenshots/settings.png)

---

## Fitur

### 🗄️ Drive pool (StableBit DrivePool)

Gabungkan beberapa disk atau folder jadi satu volume dengan redundansi.

| Fitur | Keterangan |
|---|---|
| **Duplikasi x1/x2/x3** | Tiap file disimpan di jumlah disk berbeda sesuai pilihan |
| **Aturan penempatan** | Pola glob + rentang ukuran → disk tertentu, mis. `Movies/**/*.mkv` ke disk besar |
| **Override per folder** | `photos/` wajib x3, sisanya x1 |
| **Kuota per disk** | Batas persen **dan** byte; penempatan otomatis menghindari disk penuh |
| **Peran disk** | Normal / Cache (file kecil) / Archive (cold) / Read-only |
| **Verifikasi** | Cek keberadaan + ukuran tiap salinan; mode penuh juga hash |
| **Perbaikan** | Buat ulang salinan yang hilang; hapus salinan korup |
| **Penyeimbangan** | Rencana dry-run dulu, baru terapkan. Tidak pernah memindah file bersalin tunggal |
| **Evakuasi** | Pindahkan file dari disk rusak ke disk sehat, verifikasi dulu baru hapus |
| **Tahan disk dicabut** | Sisa pool tetap jalan; file yang hilang dilaporkan "offline" |
| **Pemulihan manual** | Setiap member menyimpan `pool.json`, jadi pool bisa dibangun ulang dari disk fisik |

### ☁️ Cloud cluster (Air Cluster)

| Fitur | Keterangan |
|---|---|
| **Satu volume banyak akun** | Beban disebar ke akun dengan ruang paling lega |
| **Redundansi antar-akun** | Salinan x2/x3 selalu di akun **berbeda** |
| **Prioritas & bobot** | Isi akun prioritas rendah dulu; akun bobot 2 diisi dua kali lebih banyak |
| **Pemulihan** | Akun hilang → file dibangun ulang dari salinan lain |
| **Enkripsi opsional** | AES-256-GCM per chunk, kunci Argon2id, **tidak pernah ditulis ke config** |
| **Manifest** | Peta file → akun, dibangun ulang dengan memindai akun bila hilang |

### 🔌 Mount (Air Live Drive)

| Fitur | Keterangan |
|---|---|
| **FUSE sungguhan** | Terbukti jalan: baca, tulis, mkdir, hapus lewat kernel |
| **Baca berjangkauan** | Seek di file 4 GB cuma satu request, bukan unduh semua |
| **Cache chunk LRU** | 128 KiB per chunk, batas byte, ada statistik hit/miss |
| **Tulis tertunda** | Buffer per handle, di-flush saat simpan/tutup (seperti editor harapkan) |
| **Read-only** | Mount baca-saja benar-benar menolak tulis |
| **WinFsp** | Dideteksi di Windows dengan instruksi tepat bila belum ada |

### 🔍 Analyzer (Air Cloud Analyzer)

| Fitur | Keterangan |
|---|---|
| **Scan metadata saja** | Tidak pernah mengunduh isi file |
| **Per tipe** | Video / Audio / Gambar / Dokumen / Arsip / Kode / Lain |
| **Per tahun** | Grafik batang dari mtime |
| **Duplikat 3 tahap** | Ukuran → hash 64 KiB → hash penuh. Membaca <1% byte dibanding hash semua |
| **Sunburst** | Digambar tangan dari arc yang sudah dihitung, plus treemap squarified |
| **Pembersihan aman** | Stat ulang sebelum hapus; file yang berubah dilewati |
| **Batas aman** | Batas ukuran file yang di-hash, batas jumlah file, bisa dibatalkan |

### 🔄 Sync (Air Explorer)

| Fitur | Keterangan |
|---|---|
| **Lima mode** | Copy, Mirror, Dua arah, Inkremental, Backup |
| **Cron sungguhan** | Parser + penghitung waktu berikutnya; `*`, rentang, langkah, daftar |
| **Dry-run** | Daftar aksi per file sebelum apa pun bergerak |
| **Snapshot aman** | Dua arah tahu bedanya "file baru" dan "file dihapus" |
| **Kebijakan konflik** | Terbaru menang / sumber menang / lewati / simpan keduanya / tanya |
| **Watcher** | Deteksi perubahan lewat diff metadata, portabel ke backend cloud |

### 🩺 Disk health (StableBit Scanner)

| Fitur | Keterangan |
|---|---|
| **SMART ATA & NVMe** | Parser untuk dua bentuk JSON yang berbeda |
| **Surface scan** | Baca tiap blok, tandai yang lambat/gagal, **bisa dilanjutkan** |
| **Suhu** | Riwayat bergulir, ambang per jenis disk, bisa menjeda scan saat panas |
| **Vonis** | Sehat / Pantau / Rusak / **Tidak diketahui** — tidak pernah berpura-pura sehat |
| **Rekomendasi** | Kalimat yang bisa ditindaklanjuti, bukan angka mentah |

### 🧭 Lain-lain

- **Command palette** (`Ctrl/Cmd+K`) — lompat ke halaman mana pun
- **Pencarian global** — SQLite, 50 ribu baris di bawah 1 detik
- **Event bus** — progres pekerja muncul langsung di UI
- **Tema gelap/terang**, aksen warna, skala UI
- **Tema konsisten** — satu design system, ikon digambar sebagai garis (tanpa aset)
- **CLI setara GUI** — semua yang bisa dilakukan aplikasi bisa diskrip

---

## Backend yang didukung

Nyata, tidak dibungkus biner orang lain:

| Backend | Status | Catatan |
|---|---|---|
| **Folder lokal** | ✅ nyata | tulis atomik, baca berjangkauan, penjaga path-escape |
| **WebDAV / Nextcloud / Synology** | ✅ nyata | parser XML sendiri, basic + bearer |
| **S3 & kompatibel** (Wasabi, B2, R2, MinIO, Spaces) | ✅ nyata | SigV4 dari nol, **cocok dengan test vector AWS**, multipart |
| **SFTP** | ✅ layer protokol | v3 lengkap + teruji; butuh transport SSH untuk konek |
| **FTP / FTPS** | ✅ nyata | EPSV/PASV, listing MLSD & UNIX, resume |
| **SMB** | ⛔ menolak | menyebutkan perintah mount yang tepat, bukan setengah jadi |

Tidak ada `rclone` di mana pun. Backend cloud bicara HTTP langsung.

Detail & cara menambah: [docs/BACKENDS.md](docs/BACKENDS.md)

---

## Pasang

### Unduh dan pasang

Ambil dari **[Releases](https://github.com/zcus0/omnidrive/releases/latest)**:

| Platform | Berkas | Cara pasang |
|---|---|---|
| **Windows** | `omnidrive-windows-setup-0.5.0.exe` | Jalankan — ada shortcut, entri Add/Remove, pilihan mulai otomatis |
| **Linux (Debian/Ubuntu)** | `omnidrive_0.5.0_amd64.deb` | `sudo dpkg -i omnidrive_0.5.0_amd64.deb` |
| **macOS Apple Silicon** | `OmniDrive-0.5.0-macos.dmg` | Buka, seret ke Applications |
| Semua platform | `omnidrive-<os>-<arch>.tar.gz` / `.zip` | Ekstrak, jalankan `omnidrive` |

Installer Windows menyertakan `omnidrive.exe` + `omni.exe`, shortcut menu mulai
dan desktop, entri Add/Remove Programs, dan uninstaller yang **bertanya dulu**
sebelum menghapus data Anda. Paket `.deb` memasang wrapper di `/usr/bin` dan
entry desktop; `fuse3` dan `smartmontools` direkomendasikan tapi tidak wajib.

> Setelah install, cek dependency: `omni deps` (atau lihat Settings → System
> requirements). Aplikasi tidak pernah memasang software sendiri — ia
> menampilkan perintahnya dan Anda yang menjalankan.

### Update otomatis

Tidak perlu unduh manual lagi:

```sh
omni update --check   # lihat apakah ada versi baru
omni update           # unduh, ganti binary, selesai
```

Atau lewat GUI: **Settings → Updates**. Ada pengecekan otomatis saat startup
(bisa dimatikan), progress bar saat mengunduh, dan tombol Install. Program yang
berjalan diganti di tempat — di Linux/macOS lewat rename atomik, di Windows
binary lama dipindah aside dulu karena tidak bisa ditimpa saat berjalan.

### Build dari sumber

```sh
git clone https://github.com/zcus0/omnidrive
cd omnidrive
cargo build --release --workspace

./target/release/omnidrive          # aplikasi desktop
./target/release/omni --help        # CLI
```

**Kebutuhan sistem**

| | |
|---|---|
| Linux | `libfuse3-dev` untuk mount, `smartmontools` untuk SMART |
| Windows | [WinFsp](https://winfsp.dev/rel/) untuk mount (fitur lain jalan tanpa itu) |
| macOS | [macFUSE](https://macfuse.github.io) untuk mount |
| Semua | Rust 1.82+ |

---

## CLI

Semua yang aplikasi bisa, terminal juga bisa:

```sh
omni backends                                   # apa yang terhubung
omni dashboard                                  # satu layar total & peringatan
omni watch                                      # dashboard live tiap 2 detik

omni ls gdrive photos/2024                      # jelajah
omni search "*.mkv"                             # cari di semua backend
omni cp gdrive:photos onedrive:backup/photos    # salin, terverifikasi
omni mv gdrive:old.mkv new.mkv                  # pindah nama

omni pools                                      # daftar pool
omni pool verify media                          # cek integritas
omni pool repair media                          # perbaiki salinan
omni pool plan media                            # apa yang akan dipindah
omni pool balance media                         # seimbangkan

omni clusters                                   # daftar cluster
omni cluster rebalance photos                   # replikasi ulang

omni mount gdrive:movies ~/mnt/movies --ro      # cloud jadi drive
omni umount <id>

omni analyze onedrive --json | jq .by_category  # pemakaian ruang
omni health                                     # kesehatan disk
omni jobs                                       # pekerjaan sync
omni new-job backup gdrive:photos nas:photos mirror
omni run <id> --dry-run                         # rencana dulu
```

Semua perintah baca punya `--json` untuk skrip.

---

## Arsitektur

```
omni-gui (eframe/egui)      omni-cli (omni)
        \                       /
          omni-server  ── service layer, DTO, config, registry
         /    |     |    \    \
   omni-pool  |  omni-   omni-  omni-analyzer  omni-sync  omni-scanner  omni-index
              |  cluster mount
              |     |      |
        omni-provider (local, webdav, s3, sftp, ftp, smb)
                     |
                  omni-vfs  ── trait Vfs, mesin transfer
                     |
                  omni-core ── error, path, store atomik, hash, event
```

Satu kontrak: folder lokal, bucket S3, **pool disk**, dan **cluster akun**
semuanya mengimplementasikan `omni_vfs::Vfs`. Jadi Explorer, layer mount, dan
analyzer tidak pernah mengkhususkan satu backend pun.

Detail lengkap: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)

---

## Keamanan data

Setiap operasi yang memindahkan file pengguna mengikuti satu urutan:
**tulis salinan baru → verifikasi → baru hapus yang lama.**

Tiga bug kelas kehilangan data ditemukan lewat pengujian, bukan membaca kode:

1. **Tulis pool multi-salinan** membaca stream sekali, jadi salinan kedua dan
   seterusnya akan **kosong**. Sekarang di-spool dulu.
2. **Sync dua arah** membiarkan lintasan maju menghapus file yang hanya ada di
   tujuan, sepersekian detik sebelum menyalinnya balik.
3. **Pemulihan cluster** memercayai manifest, melaporkan file "sehat" padahal
   tinggal satu salinan.

Ketika sesuatu tidak bisa dilakukan, aplikasi mengatakannya: mount tanpa FUSE,
SMART tanpa `smartmontools`, SMB tanpa kernel client.

---

## Kredensial

Token disimpan di `<data>/tokens/<id>.json` dengan permission `0600`, **di luar
repo**. File config hanya berisi opsi non-rahasia. Tidak ada yang rahasia
pernah di-commit.

---

## Lisensi

MIT — lihat [LICENSE.md](LICENSE.md).
