# Backends

| Backend | Status | Notes |
|---|---|---|
| Local folder | real | atomic writes, ranged reads, path-escape guard |
| WebDAV | real | PROPFIND/MKCOL/MOVE/COPY, own XML parser, basic + bearer |
| S3 | real | SigV4 verified against the AWS test vectors, ListObjectsV2, CopyObject, multipart |
| SFTP | protocol real | full v3 packet layer; needs an SSH transport to connect |
| FTP / FTPS | real | EPSV/PASV, MLSD and UNIX listings, REST resume |
| SMB | refuses | says so with the exact mount command instead of pretending |

Nothing shells out to rclone. The cloud backends speak HTTP directly.

## Adding one

1. Write a module in `crates/omni-provider/src/` implementing `Vfs`.
2. Implement `BackendFactory` with the fields the settings form should show.
3. Add it to `factories()` in `lib.rs`.

The registry, the wizard, the CLI and the explorer pick it up automatically.

## What is honest rather than faked

- `SMB` returns `Unsupported` naming the share and the command to mount it.
- `SFTP` without a linked SSH transport returns `Unsupported` naming the host.
- `mount` returns `Unsupported` when `/dev/fuse` or WinFsp is missing.
- Scanner reports `Unknown` health when SMART cannot be read.
- Every provider declares its `Caps`, so the UI greys out what would fail.
