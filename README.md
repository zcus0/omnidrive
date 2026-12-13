# OmniDrive

**One app for seven storage tools.** Drive pooling, cloud clustering, cloud
mounting, a dual-pane manager, synchronisation, disk health and usage analysis —
in a single native program, written in Rust.

No web view. No npm. No JavaScript. 8.4 MB, starts in 37 ms.

```
┌──────────────────────────────────────────────────────────────┐
│ OmniDrive 0.4.0                          Search   Commands   │
├─────────────┬────────────────────────────────────────────────┤
│ Dashboard   │  Pools — DrivePool lokal                       │
│ Drives      │  ┌──────────────┬───────────────────────────┐  │
│ ─────────   │  │ Media        │ CAPACITY  USED   FILES    │  │
│ Pools       │  │  3 disks     │ 12 TB     4.1 TB 281k     │  │
│ Cluster     │  │  x2 copies   │                           │  │
│ Mounts      │  │  ▓▓▓▓▓▓▓░░░░░░░░░░░░░░░░░░░  34%          │  │
│ ─────────   │  └──────────────┴───────────────────────────┘  │
│ Explorer    │  Disk   Path        Used      Status          │
│ Sync        │  disk1  /mnt/d1     ▓▓▓▓▓ 2.1/4 TB   healthy  │
│ Analyzer    │  disk2  /mnt/d2     ▓▓▓░░ 1.4/4 TB   healthy  │
│ ─────────   │  disk3  /mnt/d3     ▓▓░░░ 0.6/4 TB   healthy  │
│ Health      │                                                │
│ Settings    │  [Verify] [Repair] [Replicate] [Plan balance]  │
└─────────────┴────────────────────────────────────────────────┘
```

## What it replaces

| The original | In OmniDrive |
|---|---|
| StableBit DrivePool | **Pools** — many disks as one volume, x1–x3 copies, rules, quota, self-healing |
| StableBit CloudDrive | the same guarantees over cloud accounts |
| StableBit Scanner | **Disk health** — SMART, resumable surface scans, evacuation |
| Air Explorer | **Explorer** — two panes, any backend on each side |
| Air Cluster | **Clusters** — many accounts as one volume, copies on different accounts |
| Air Live Drive | **Mounts** — a cloud folder as a real drive via FUSE |
| Air Cloud Analyzer | **Analyzer** — what is using the space, and what is duplicated |

## Install

```sh
cargo build --release --workspace
./target/release/omnidrive        # the desktop app
./target/release/omni --help      # the CLI
```

Linux needs `libfuse3-dev` to mount. Mounting on Windows needs
[WinFsp](https://winfsp.dev/rel/); everything else works without it. Disk health
needs `smartmontools`.

## Use

Everything the app does, the CLI does:

```sh
omni backends                                   # what is connected
omni ls gdrive photos/2024                      # browse
omni cp gdrive:photos onedrive:backup/photos    # copy, verified
omni search "*.mkv"                             # find across every backend
omni analyze onedrive --json | jq .by_category  # what is using the space
omni pool plan media                            # what balance would move
omni mount gdrive:movies ~/mnt/movies --ro      # a cloud folder as a drive
omni watch                                      # live dashboard
```

## Backends

Real, not wrapped around someone else's binary:

- **Local folder** — atomic writes, ranged reads
- **WebDAV / Nextcloud / Synology** — own XML parser, basic and bearer auth
- **S3 and compatible** — SigV4 from scratch, verified against the AWS test vectors
- **SFTP** — the full v3 packet layer
- **FTP / FTPS** — EPSV/PASV, MLSD and UNIX listings, resume
- **SMB** — refused with the exact command to mount it, rather than half-implemented

See [docs/BACKENDS.md](docs/BACKENDS.md). Adding one is a module plus one line
in `factories()`; the wizard, CLI and explorer pick it up automatically.

## How it is built

Twelve crates. `omni-vfs` is one trait that a local folder, an S3 bucket, a pool
of disks and a cluster of accounts all implement — so nothing above it
special-cases a backend. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

421 tests. `cargo test --workspace`.

## Data safety

Every operation that moves a user's file follows one order: **write the new copy,
verify it, then remove the old one.** The pool spools multi-copy writes so a
stream is never consumed twice. Two-way sync decides deletions from a saved
snapshot, so it cannot mistake a new file for a deleted one. Cluster health
counts copies that actually read, not copies the manifest remembers.

When something cannot be done it says so: mounting without FUSE, SMART on a
machine without `smartmontools`, SMB without a kernel client.

## Credentials

Tokens are stored in `<data>/tokens/<id>.json` with `0600` permissions, outside
the repository. Config files hold only non-secret options. Nothing secret is
ever committed.

## Licence

MIT — see [LICENSE.md](LICENSE.md).
