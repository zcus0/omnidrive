//! The virtual filesystem contract.
//!
//! A [`Vfs`] is one addressable store: a local disk, a Dropbox account, a
//! WebDAV server, a drive pool, a cluster of accounts, or an encrypted vault.
//! Composites (pool, cluster) implement the same trait, so the Explorer, the
//! mount layer and the analyzer never special-case a backend.

pub mod backends;
pub mod transfer;

pub use backends::{BackendFactory, Build, Credentials, Field, FieldKind, MemoryProvider, ProviderConfig, Registry};
pub use transfer::{copy_tree, verify, ConflictPolicy, CopyOptions, CopyReport, Mode, StatsSnapshot};

use omni_core::job::Cancel;
use omni_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::Duration;

/// Where a file lives, independent of which backend serves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Path relative to the backend root, no leading slash.
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix seconds, 0 when the backend does not say.
    pub modified: u64,
    /// Backend-specific opaque id (drive id, inode, etag).
    pub id: Option<String>,
    /// Content hash when the backend already knows it (never computed here).
    pub hash: Option<String>,
    pub mime: Option<String>,
}

impl Entry {
    pub fn dir(path: &str) -> Self {
        Self {
            path: path.to_string(),
            name: leaf(path).to_string(),
            is_dir: true,
            size: 0,
            modified: 0,
            id: None,
            hash: None,
            mime: None,
        }
    }

    pub fn file(path: &str, size: u64) -> Self {
        Self {
            path: path.to_string(),
            name: leaf(path).to_string(),
            is_dir: false,
            size,
            modified: 0,
            id: None,
            hash: None,
            mime: None,
        }
    }

    pub fn extension(&self) -> &str {
        self.name.rsplit_once('.').map(|(_, e)| e).unwrap_or("")
    }
}

/// Last component of a path ("a/b/c.txt" -> "c.txt").
pub fn leaf(path: &str) -> &str {
    path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("")
}

/// Parent of a path ("a/b/c.txt" -> "a/b"), "" at the root.
pub fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[..i],
        None => "",
    }
}

/// Space reported by a backend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub total: u64,
    pub free: u64,
    pub used: u64,
}

impl Space {
    pub fn new(total: u64, free: u64) -> Self {
        Self {
            total,
            free,
            used: total.saturating_sub(free),
        }
    }
    pub fn used_pct(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f64 / self.total as f64 * 100.0) as f32
        }
    }
}

/// What a backend can do, so the UI hides what would fail rather than erroring.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Caps {
    /// `copy` is done inside the backend instead of streaming through us.
    pub server_side_copy: bool,
    /// A ranged read is a real range request, not a full download.
    pub ranged_read: bool,
    /// Uploads can be resumed after an interruption.
    pub resumable_upload: bool,
    /// Empty directories exist as objects.
    pub empty_dirs: bool,
    /// Backend reports a content hash of its own.
    pub native_hash: bool,
    /// Rename is a metadata operation, not copy+delete.
    pub cheap_rename: bool,
    /// Moving a file to another file is atomic.
    pub atomic_move: bool,
    /// Paths are case sensitive.
    pub case_sensitive: bool,
    /// Backend has a real quota we can read.
    pub reports_quota: bool,
    /// Many small requests are expensive; batch where possible.
    pub rate_limited: bool,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            server_side_copy: false,
            ranged_read: true,
            resumable_upload: false,
            empty_dirs: true,
            native_hash: false,
            cheap_rename: true,
            atomic_move: true,
            case_sensitive: true,
            reports_quota: false,
            rate_limited: false,
        }
    }
}

impl Caps {
    /// A remote object store: no empty dirs, copy is re-upload, rename is a move.
    pub fn object_store() -> Self {
        Self {
            server_side_copy: false,
            ranged_read: true,
            resumable_upload: true,
            empty_dirs: false,
            native_hash: true,
            cheap_rename: false,
            atomic_move: false,
            case_sensitive: true,
            reports_quota: false,
            rate_limited: true,
        }
    }

    /// A POSIX-like local filesystem.
    pub fn posix() -> Self {
        Self {
            server_side_copy: true,
            ranged_read: true,
            resumable_upload: false,
            empty_dirs: true,
            native_hash: false,
            cheap_rename: true,
            atomic_move: true,
            case_sensitive: true,
            reports_quota: true,
            rate_limited: false,
        }
    }
}

/// What kind of backend this is; drives icons and capability defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    Local,
    Sftp,
    Ftp,
    WebDav,
    Smb,
    S3,
    GoogleDrive,
    OneDrive,
    Dropbox,
    Box,
    Mega,
    Pcloud,
    Yandex,
    Icloud,
    Nextcloud,
    Synology,
    Pool,
    Cluster,
    Vault,
    Memory,
}

impl BackendKind {
    pub fn label(self) -> &'static str {
        match self {
            BackendKind::Local => "Local disk",
            BackendKind::Sftp => "SFTP",
            BackendKind::Ftp => "FTP",
            BackendKind::WebDav => "WebDAV",
            BackendKind::Smb => "SMB / CIFS",
            BackendKind::S3 => "S3 compatible",
            BackendKind::GoogleDrive => "Google Drive",
            BackendKind::OneDrive => "OneDrive",
            BackendKind::Dropbox => "Dropbox",
            BackendKind::Box => "Box",
            BackendKind::Mega => "MEGA",
            BackendKind::Pcloud => "pCloud",
            BackendKind::Yandex => "Yandex Disk",
            BackendKind::Icloud => "iCloud Drive",
            BackendKind::Nextcloud => "Nextcloud",
            BackendKind::Synology => "Synology",
            BackendKind::Pool => "Drive pool",
            BackendKind::Cluster => "Cloud cluster",
            BackendKind::Vault => "Encrypted vault",
            BackendKind::Memory => "In memory",
        }
    }
}

/// The contract. Every method is blocking; callers run it on a worker thread.
pub trait Vfs: Send + Sync + std::fmt::Debug {
    /// Stable id used in configs and mount records.
    fn id(&self) -> &str;

    fn kind(&self) -> BackendKind;

    fn caps(&self) -> Caps {
        Caps::default()
    }

    /// One directory level. An empty path is the root.
    fn list(&self, path: &str) -> Result<Vec<Entry>>;

    /// Metadata for a single path.
    fn stat(&self, path: &str) -> Result<Entry>;

    fn create_dir(&self, path: &str) -> Result<()>;

    /// Stream `len` bytes starting at `offset` (0 = to end of file).
    ///
    /// The reader is driven by the caller, so a transfer can be throttled and
    /// cancelled without the backend knowing about either.
    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>>;

    /// Write a whole file, replacing any existing one. Returns final metadata.
    fn write(&self, path: &str, src: &mut dyn Read, size_hint: u64, cancel: &Cancel)
        -> Result<Entry>;

    fn delete(&self, path: &str) -> Result<()>;

    fn rename(&self, from: &str, to: &str) -> Result<()>;

    /// Copy inside this backend. The default streams through the host, which is
    /// correct for every backend but only fast when the backend cannot do better.
    fn copy(&self, from: &str, to: &str) -> Result<Entry> {
        let meta = self.stat(from)?;
        if meta.is_dir {
            return Err(Error::Unsupported {
                backend: self.id().to_string(),
                op: "recursive copy".into(),
            });
        }
        let cancel = Cancel::new();
        let mut stream = self.read(from, 0, None)?;
        self.write(to, &mut stream, meta.size, &cancel)
    }

    /// Total/free bytes. `None` when the backend does not know.
    fn space(&self) -> Result<Option<Space>> {
        Ok(None)
    }

    /// Cheap liveness check used by the dashboard.
    fn ping(&self) -> Result<Duration> {
        let t = std::time::Instant::now();
        self.list("")?;
        Ok(t.elapsed())
    }

    /// Human label for menus.
    fn label(&self) -> String {
        self.id().to_string()
    }
}

/// Read a whole file into memory with a size ceiling.
pub fn read_all(vfs: &dyn Vfs, path: &str, max: u64) -> Result<Vec<u8>> {
    let meta = vfs.stat(path)?;
    if meta.size > max {
        return Err(Error::Invalid(format!(
            "'{path}' is {} bytes, above the {max} byte ceiling",
            meta.size
        )));
    }
    let mut r = vfs.read(path, 0, None)?;
    let mut out = Vec::with_capacity(meta.size as usize);
    r.read_to_end(&mut out)?;
    Ok(out)
}

/// Walk every file under `root` recursively, skipping errors on sub-paths.
pub fn walk(vfs: &dyn Vfs, root: &str) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_string()];
    while let Some(dir) = stack.pop() {
        let entries = match vfs.list(&dir) {
            Ok(e) => e,
            Err(_) if dir != root => continue,
            Err(e) => return Err(e),
        };
        for e in entries {
            if e.is_dir {
                stack.push(e.path.clone());
                out.push(e);
            } else {
                out.push(e);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_helpers() {
        assert_eq!(leaf("a/b/c.txt"), "c.txt");
        assert_eq!(leaf("c.txt"), "c.txt");
        assert_eq!(leaf(""), "");
        assert_eq!(parent("a/b/c.txt"), "a/b");
        assert_eq!(parent("c.txt"), "");
    }

    #[test]
    fn entry_extension_and_names() {
        let e = Entry::file("a/Big.MKV", 10);
        assert_eq!(e.name, "Big.MKV");
        assert_eq!(e.extension(), "MKV");
        assert_eq!(Entry::file("noext", 1).extension(), "");
        assert!(Entry::dir("a/b").is_dir);
    }

    #[test]
    fn space_math() {
        let s = Space::new(100, 25);
        assert_eq!(s.used, 75);
        assert!((s.used_pct() - 75.0).abs() < 0.01);
        assert_eq!(Space::default().used_pct(), 0.0);
    }
}
