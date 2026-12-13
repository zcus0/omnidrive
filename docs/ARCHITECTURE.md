# Architecture

OmniDrive is a Rust workspace. Every layer below the GUI is usable on its own,
which is what makes the CLI and the desktop app genuinely equal.

```
omni-gui (eframe/egui)      omni-cli (omni)
        \                       /
         \                     /
          omni-server  ── service layer, DTOs, config, registry
         /    |     |    \    \
   omni-pool  |  omni-   omni-  omni-analyzer  omni-sync  omni-scanner  omni-index
              |  cluster mount
              |     |      |
        omni-provider (local, webdav, s3, sftp, ftp, smb)
                     |
                  omni-vfs  ── the Vfs trait, transfer engine
                     |
                  omni-core ── errors, paths, atomic store, hashing, events
```

## The one contract

Everything that can hold files implements `omni_vfs::Vfs`:

- a local folder, a WebDAV server, an S3 bucket, an SFTP account
- a pool of disks (`omni-pool`)
- a cluster of cloud accounts (`omni-cluster`)

Because composites implement the same trait as leaves, the Explorer, the mount
layer and the analyzer never special-case a backend. One `copy_tree` moves bytes
between any two of them, with verification and a conflict policy.

## Data safety

The pool is the part where a bug costs someone their files, so it follows one
order everywhere: **write a new copy, verify it, then remove the old one.**

- Multi-copy writes spool to a scratch file first, because a stream can only be
  read once — without that, the second copy would be empty.
- A pool index is a cache over the disks; `FileIndex::scan` rebuilds it from
  what is really there, so a pool survives a lost config.
- Two-way sync decides deletions once, from a saved snapshot. A file that is
  missing now but was not there last run was never deleted, and must not be
  propagated as a delete.
- Cluster health counts copies that actually read, not copies the manifest
  remembers.

## Concurrency

No async runtime. Workers are threads; long jobs take a `Cancel` and publish
progress on a `Bus`. The GUI drains the bus once per frame and never touches a
disk or a socket on the UI thread.

## Where things are stored

| What | Where |
|---|---|
| Settings, provider list | `<data>/settings.json`, `<data>/providers.json` |
| Secrets | `<data>/tokens/<id>.json`, mode 0600, never in the repo |
| Pools | `<data>/pools.json`, plus `.omnipool/<pool>/pool.json` on every member |
| Clusters | `<data>/clusters.json`, manifests under `<data>/clusters/` |
| Search index | `<data>/index.sqlite` (WAL) |
| Surface scan state | `<data>/scans/<device>.json`, so a scan resumes |
| Scan cache | `<cache>/` |

`OMNIDRIVE_DATA_DIR` moves all of it (portable installs, tests).
