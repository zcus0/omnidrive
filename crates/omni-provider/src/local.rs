//! A local filesystem backend.
//!
//! Nothing clever: `std::fs`, with the durability guarantees a pool needs
//! (temp-then-rename) and ranged reads via `seek`.

use omni_core::job::Cancel;
use omni_core::{paths, Error, Result};
use omni_vfs::{BackendKind, BackendFactory, Build, Caps, Entry, Field, Space, Vfs};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct LocalFactory;

impl BackendFactory for LocalFactory {
    fn kind(&self) -> BackendKind {
        BackendKind::Local
    }

    fn needs_auth(&self) -> bool {
        false
    }

    fn fields(&self) -> Vec<Field> {
        vec![Field::text("root", "Folder")
            .required()
            .help("Absolute path to the folder this backend exposes")]
    }

    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        let root = b.config.required("root")?;
        let path = PathBuf::from(root);
        if !path.is_dir() {
            return Err(Error::NotFound(format!(
                "{} is not a directory",
                path.display()
            )));
        }
        let fsync = b.config.opt("fsync").map(|v| v != "false").unwrap_or(true);
        Ok(Arc::new(
            LocalFs::new(b.config.id.clone(), path, b.config.read_only).with_fsync(fsync),
        ))
    }
}

pub struct LocalFs {
    id: String,
    root: PathBuf,
    read_only: bool,
    /// Flush each file to disk before reporting success.
    fsync: bool,
}

impl std::fmt::Debug for LocalFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalFs")
            .field("id", &self.id)
            .field("root", &self.root)
            .finish()
    }
}

impl LocalFs {
    pub fn new(id: impl Into<String>, root: PathBuf, read_only: bool) -> Self {
        Self {
            id: id.into(),
            root,
            read_only,
            fsync: true,
        }
    }

    /// Turn per-file fsync on or off. Off is much faster for bulk copies; on is
    /// what keeps a power cut from losing the file just written.
    pub fn with_fsync(mut self, fsync: bool) -> Self {
        self.fsync = fsync;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a remote path, refusing anything that escapes the root.
    fn full(&self, path: &str) -> Result<PathBuf> {
        let rel = omni_core::hash::normalize_path(path)?;
        let p = if rel.is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        };
        // Cheap belt-and-braces: the normaliser already rejects `..`, but a
        // symlink inside the root could still point outside it.
        if !p.starts_with(&self.root) {
            return Err(Error::Path(format!("'{path}' is outside {}", self.root.display())));
        }
        Ok(p)
    }

    fn relative(&self, p: &Path) -> String {
        p.strip_prefix(&self.root)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default()
    }

    fn entry_for(&self, p: &Path, md: &std::fs::Metadata) -> Entry {
        let path = self.relative(p);
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let modified = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Entry {
            path,
            name,
            is_dir: md.is_dir(),
            size: if md.is_dir() { 0 } else { md.len() },
            modified,
            id: None,
            hash: None,
            mime: None,
        }
    }

    fn guard_write(&self) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!(
                "backend '{}' is read-only",
                self.id
            )));
        }
        Ok(())
    }
}

/// Directories the pool and vault engines keep their bookkeeping in; the
/// explorer hides them so a member disk looks like a normal folder.
fn is_bookkeeping(name: &str) -> bool {
    name == omni_core::layout::POOL_ROOT || name == omni_core::layout::VAULT
}

impl Vfs for LocalFs {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> BackendKind {
        BackendKind::Local
    }

    fn caps(&self) -> Caps {
        Caps::posix()
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let dir = self.full(path)?;
        let mut out = Vec::new();
        let rd = std::fs::read_dir(&dir).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound(path.to_string())
            } else {
                Error::Io(e)
            }
        })?;
        for e in rd {
            let e = e?;
            let name = e.file_name().to_string_lossy().to_string();
            if is_bookkeeping(&name) {
                continue;
            }
            let p = e.path();
            let md = match e.metadata() {
                Ok(m) => m,
                // A file removed between readdir and stat is simply gone.
                Err(_) => continue,
            };
            out.push(self.entry_for(&p, &md));
        }
        Ok(out)
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        let p = self.full(path)?;
        let md = std::fs::metadata(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(path.to_string()),
            _ => Error::Io(e),
        })?;
        Ok(self.entry_for(&p, &md))
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let p = self.full(path)?;
        std::fs::create_dir_all(&p)?;
        Ok(())
    }

    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>> {
        let p = self.full(path)?;
        let mut f = std::fs::File::open(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(path.to_string()),
            _ => Error::Io(e),
        })?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset))?;
        }
        Ok(match len {
            // `take` gives the exact window the caller asked for.
            Some(n) => Box::new(f.take(n)),
            None => Box::new(f),
        })
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn Read,
        size_hint: u64,
        cancel: &Cancel,
    ) -> Result<Entry> {
        self.guard_write()?;
        let p = self.full(path)?;
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Stream to a sibling temp file, then rename. A crash leaves either the
        // old file or the new one — never a truncated one.
        let tmp = p.with_file_name(format!(
            "{}.{}.omnitmp",
            p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            std::process::id()
        ));
        let mut out = std::fs::File::create(&tmp)?;
        let mut buf = vec![0u8; 1 << 20];
        let mut written = 0u64;
        let res = (|| -> Result<()> {
            loop {
                cancel.check()?;
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                use std::io::Write;
                out.write_all(&buf[..n])?;
                written += n as u64;
            }
            if self.fsync {
                out.sync_all()?;
            }
            Ok(())
        })();
        drop(out);
        if let Err(e) = res {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        if size_hint > 0 && written != size_hint {
            let _ = std::fs::remove_file(&tmp);
            return Err(Error::Corrupt(format!(
                "wrote {written} bytes for '{}', expected {size_hint}",
                path
            )));
        }
        if cfg!(windows) && p.exists() {
            let _ = std::fs::remove_file(&p);
        }
        std::fs::rename(&tmp, &p)?;
        self.stat(path)
    }

    fn delete(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let p = self.full(path)?;
        let md = std::fs::metadata(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(path.to_string()),
            _ => Error::Io(e),
        })?;
        if md.is_dir() {
            std::fs::remove_dir_all(&p)?;
        } else {
            std::fs::remove_file(&p)?;
        }
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.guard_write()?;
        let a = self.full(from)?;
        let b = self.full(to)?;
        if let Some(parent) = b.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if cfg!(windows) && b.exists() {
            let _ = std::fs::remove_file(&b);
        }
        std::fs::rename(&a, &b)?;
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> Result<Entry> {
        self.guard_write()?;
        let a = self.full(from)?;
        let b = self.full(to)?;
        let meta = std::fs::metadata(&a)?;
        if meta.is_dir() {
            return Err(Error::Unsupported {
                backend: self.id.clone(),
                op: "recursive copy; use transfer::copy_tree".into(),
            });
        }
        std::fs::copy(&a, &b)?;
        self.stat(to)
    }

    fn space(&self) -> Result<Option<Space>> {
        let (total, free) = paths::space(&self.root);
        if total == 0 {
            return Ok(None);
        }
        Ok(Some(Space::new(total, free)))
    }

    fn label(&self) -> String {
        self.id.clone()
    }
}

/// Read a small file from disk without going through the trait (tests, config).
pub fn read_small(path: &Path, max: u64) -> Result<Vec<u8>> {
    let md = std::fs::metadata(path)?;
    if md.len() > max {
        return Err(Error::Invalid(format!(
            "{} is {} bytes, above the {max} byte ceiling",
            path.display(),
            md.len()
        )));
    }
    Ok(std::fs::read(path)?)
}

/// Skip the pool bookkeeping dirs when walking a member disk by hand.
pub fn walk_visible(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if is_bookkeeping(&name) {
                continue;
            }
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(_) => out.push(p),
                Err(_) => {}
            }
        }
    }
    out.sort();
    out
}

/// Used by the mount layer to hand back a plain file handle.
pub fn cursor_of(data: Vec<u8>) -> Box<dyn Read + Send> {
    Box::new(Cursor::new(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-local-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn fs_at(tag: &str) -> (LocalFs, PathBuf) {
        let d = tmp(tag);
        (LocalFs::new("l1", d.clone(), false), d)
    }

    fn put(v: &LocalFs, path: &str, data: &[u8]) {
        v.write(path, &mut Cursor::new(data.to_vec()), data.len() as u64, &Cancel::new())
            .unwrap();
    }

    #[test]
    fn write_read_and_list() {
        let (v, d) = fs_at("basic");
        put(&v, "a/b.txt", b"hello");
        assert_eq!(v.stat("a/b.txt").unwrap().size, 5);
        let mut s = String::new();
        v.read("a/b.txt", 0, None).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello");
        let names: Vec<String> = v.list("a").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["b.txt".to_string()]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn ranged_read_does_not_load_the_whole_file() {
        let (v, d) = fs_at("range");
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        put(&v, "big.bin", &data);
        let mut out = Vec::new();
        v.read("big.bin", 100, Some(10)).unwrap().read_to_end(&mut out).unwrap();
        assert_eq!(out, &data[100..110]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn path_escape_is_rejected() {
        let (v, d) = fs_at("escape");
        assert!(v.full("../../etc/passwd").is_err());
        assert!(v.full("/etc/passwd").is_ok()); // absolute becomes root-relative
        assert_eq!(v.full("/etc/passwd").unwrap(), d.join("etc/passwd"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn read_only_backend_refuses_writes() {
        let d = tmp("ro");
        let v = LocalFs::new("l2", d.clone(), true);
        assert!(v
            .write("x", &mut Cursor::new(b"1".to_vec()), 1, &Cancel::new())
            .is_err());
        assert!(v.delete("x").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_cancelled_write_leaves_the_old_file_intact() {
        let (v, d) = fs_at("cancel");
        put(&v, "keep.txt", b"original");
        let cancel = Cancel::new();
        cancel.cancel("stop");
        let err = v.write("keep.txt", &mut Cursor::new(b"new".to_vec()), 3, &cancel);
        assert!(err.is_err());
        let mut s = String::new();
        v.read("keep.txt", 0, None).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "original", "the previous version must survive");
        // and no temp file is left behind
        let leftovers: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains("omnitmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn size_mismatch_is_an_error() {
        let (v, d) = fs_at("size");
        let err = v.write("x.bin", &mut Cursor::new(b"abc".to_vec()), 99, &Cancel::new());
        assert!(matches!(err, Err(Error::Corrupt(_))));
        assert!(v.stat("x.bin").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn bookkeeping_dirs_are_hidden() {
        let (v, d) = fs_at("hide");
        std::fs::create_dir_all(d.join(omni_core::layout::POOL_ROOT)).unwrap();
        put(&v, "visible.txt", b"x");
        let names: Vec<String> = v.list("").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["visible.txt".to_string()]);
        assert_eq!(walk_visible(&d).len(), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn rename_copy_delete() {
        let (v, d) = fs_at("rcd");
        put(&v, "a.txt", b"data");
        v.rename("a.txt", "sub/b.txt").unwrap();
        assert!(v.stat("a.txt").is_err());
        assert_eq!(v.stat("sub/b.txt").unwrap().size, 4);
        v.copy("sub/b.txt", "sub/c.txt").unwrap();
        assert_eq!(v.stat("sub/c.txt").unwrap().size, 4);
        v.delete("sub").unwrap();
        assert!(v.stat("sub").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn factory_validates_the_root() {
        let f = LocalFactory;
        let mut cfg = omni_vfs::ProviderConfig::new("x", "X", BackendKind::Local);
        let b = Build {
            config: cfg.clone(),
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        assert!(f.build(&b).is_err(), "no root set");
        cfg.options.insert("root".into(), "/definitely/not/here".into());
        let b = Build {
            config: cfg.clone(),
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        assert!(f.build(&b).is_err(), "missing directory");
        let d = tmp("factory");
        cfg.options.insert("root".into(), d.to_string_lossy().to_string());
        let b = Build {
            config: cfg,
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        assert!(f.build(&b).is_ok());
        let _ = std::fs::remove_dir_all(d);
    }
}
