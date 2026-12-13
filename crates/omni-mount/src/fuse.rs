//! The real filesystem: a `fuser::Filesystem` backed by any `Vfs`.
//!
//! Reads are ranged, so seeking in a 4 GB cloud file costs one request. Writes
//! are buffered per open handle and flushed on save/close, which is what an
//! editor expects. Every operation maps a backend error to the errno a program
//! understands.

#![cfg(unix)]

use crate::cache::ChunkCache;
use omni_core::job::Cancel;
use omni_vfs::Vfs;
use fuser::{
    BsdFileFlags, Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags,
    Generation, INodeNo, LockOwner, MountOption, OpenFlags, ReplyAttr, ReplyCreate, ReplyData,
    ReplyDirectory, ReplyDirectoryPlus, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyStatfs, ReplyWrite,
    Request, SessionACL, TimeOrNow, WriteFlags,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TTL: Duration = Duration::from_secs(2);
const ROOT_INO: u64 = 1;

/// An open file: its path, and the writes not yet flushed.
struct Handle {
    path: String,
    /// Bytes written but not yet sent to the backend, keyed by offset.
    dirty: Vec<(u64, Vec<u8>)>,
    /// Bytes to truncate to on flush, when the file was opened with O_TRUNC.
    truncate_to: Option<u64>,
    written_total: u64,
}

impl Handle {
    fn new(path: String) -> Self {
        Self {
            path,
            dirty: Vec::new(),
            truncate_to: None,
            written_total: 0,
        }
    }

    /// The file's content after applying (or discarding) pending writes is what
    /// the backend gets; for streaming backends we hold the whole body.
    fn assemble(&self, base: Vec<u8>) -> Vec<u8> {
        let mut out = match self.truncate_to {
            Some(n) => {
                let n = n as usize;
                if base.len() > n {
                    base[..n].to_vec()
                } else {
                    let mut v = base;
                    v.resize(n, 0);
                    v
                }
            }
            None => base,
        };
        for (off, data) in &self.dirty {
            let start = *off as usize;
            let end = start + data.len();
            if out.len() < end {
                out.resize(end, 0);
            }
            out[start..end].copy_from_slice(data);
        }
        out
    }
}

/// The mounted filesystem.
pub struct FuseFs {
    vfs: Arc<dyn Vfs>,
    cache: ChunkCache,
    read_only: bool,
    /// Path -> inode, and back. Entries are never reused within a mount, which
    /// keeps a stale inode from resolving to the wrong file.
    ino_of: Mutex<HashMap<String, u64>>,
    path_of: Mutex<HashMap<u64, String>>,
    next_ino: AtomicU64,
    handles: Mutex<HashMap<u64, Handle>>,
    next_fh: AtomicU64,
    uid: u32,
    gid: u32,
}

impl std::fmt::Debug for FuseFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FuseFs")
            .field("vfs", &self.vfs.id())
            .field("read_only", &self.read_only)
            .finish()
    }
}

impl FuseFs {
    pub fn new(vfs: Arc<dyn Vfs>, read_only: bool, cache_bytes: u64) -> Self {
        let mut ino_of = HashMap::new();
        let mut path_of = HashMap::new();
        ino_of.insert(String::new(), ROOT_INO);
        path_of.insert(ROOT_INO, String::new());
        Self {
            vfs,
            cache: ChunkCache::new(cache_bytes),
            read_only,
            ino_of: Mutex::new(ino_of),
            path_of: Mutex::new(path_of),
            next_ino: AtomicU64::new(ROOT_INO + 1),
            handles: Mutex::new(HashMap::new()),
            next_fh: AtomicU64::new(1),
            uid: current_uid(),
            gid: current_gid(),
        }
    }

    fn ino_for(&self, path: &str) -> u64 {
        if let Some(i) = self.ino_of.lock().get(path) {
            return *i;
        }
        let ino = self.next_ino.fetch_add(1, Ordering::Relaxed);
        self.ino_of.lock().insert(path.to_string(), ino);
        self.path_of.lock().insert(ino, path.to_string());
        ino
    }

    fn path_for(&self, ino: u64) -> Option<String> {
        self.path_of.lock().get(&ino).cloned()
    }

    fn attr(&self, path: &str, is_dir: bool, size: u64, modified: u64) -> FileAttr {
        let mtime = UNIX_EPOCH + Duration::from_secs(modified);
        FileAttr {
            ino: INodeNo(self.ino_for(path)),
            size,
            blocks: size.div_ceil(512),
            atime: SystemTime::now(),
            mtime,
            ctime: mtime,
            crtime: mtime,
            kind: if is_dir {
                FileType::Directory
            } else {
                FileType::RegularFile
            },
            perm: if is_dir {
                0o755
            } else if self.read_only {
                0o444
            } else {
                0o644
            },
            nlink: if is_dir { 2 } else { 1 },
            uid: self.uid,
            gid: self.gid,
            rdev: 0,
            flags: 0,
            blksize: 4096,
        }
    }

    fn errno(e: &omni_core::Error) -> Errno {
        use omni_core::Error as E;
        match e {
            E::NotFound(_) => Errno::ENOENT,
            E::Exists(_) => Errno::EEXIST,
            E::Auth(_) => Errno::EACCES,
            E::Invalid(_) | E::Path(_) => Errno::EINVAL,
            E::Quota(_) => Errno::EDQUOT,
            E::Unsupported { .. } => Errno::ENOSYS,
            E::Cancelled => Errno::EINTR,
            E::Corrupt(_) => Errno::EIO,
            E::Io(io) => match io.kind() {
                std::io::ErrorKind::NotFound => Errno::ENOENT,
                std::io::ErrorKind::PermissionDenied => Errno::EACCES,
                std::io::ErrorKind::AlreadyExists => Errno::EEXIST,
                std::io::ErrorKind::WriteZero => Errno::ENOSPC,
                _ => Errno::EIO,
            },
            E::Network(_) | E::Http { .. } => Errno::ECONNABORTED,
            _ => Errno::EIO,
        }
    }

    /// Send one handle's buffered writes to the backend.
    fn flush_handle(&self, fh: u64) -> omni_core::Result<()> {
        let (path, data) = {
            let mut handles = self.handles.lock();
            let Some(h) = handles.get_mut(&fh) else {
                return Ok(());
            };
            if h.dirty.is_empty() && h.truncate_to.is_none() {
                return Ok(());
            }
            let path = h.path.clone();
            let base = match self.vfs.read(&path, 0, None) {
                Ok(mut r) => {
                    use std::io::Read;
                    let mut v = Vec::new();
                    let _ = r.read_to_end(&mut v);
                    v
                }
                Err(omni_core::Error::NotFound(_)) => Vec::new(),
                Err(e) => return Err(e),
            };
            let data = h.assemble(base);
            h.dirty.clear();
            h.truncate_to = None;
            (path, data)
        };
        let mut cursor = std::io::Cursor::new(data.clone());
        self.vfs
            .write(&path, &mut cursor, data.len() as u64, &Cancel::new())?;
        self.cache.invalidate(&path);
        Ok(())
    }
}

fn current_uid() -> u32 {
    // SAFETY: getuid takes no arguments and cannot fail.
    unsafe { getuid() }
}
fn current_gid() -> u32 {
    // SAFETY: getgid takes no arguments and cannot fail.
    unsafe { getgid() }
}
extern "C" {
    fn getuid() -> u32;
    fn getgid() -> u32;
}

impl Filesystem for FuseFs {
    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let Some(parent_path) = self.path_for(u64::from(parent)) else {
            return reply.error(Errno::ENOENT);
        };
        let name = name.to_string_lossy().to_string();
        let path = if parent_path.is_empty() {
            name
        } else {
            format!("{parent_path}/{name}")
        };
        match self.vfs.stat(&path) {
            Ok(e) => {
                let attr = self.attr(&path, e.is_dir, e.size, e.modified);
                reply.entry(&TTL, &attr, Generation(0));
            }
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        let Some(path) = self.path_for(u64::from(ino)) else {
            return reply.error(Errno::ENOENT);
        };
        let result = if path.is_empty() {
            Ok(omni_vfs::Entry::dir(""))
        } else {
            self.vfs.stat(&path)
        };
        match result {
            Ok(e) => {
                let attr = self.attr(&path, e.is_dir, e.size, e.modified);
                reply.attr(&TTL, &attr);
            }
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn setattr(
        &self,
        _req: &Request,
        ino: INodeNo,
        _mode: Option<u32>,
        _uid: Option<u32>,
        _gid: Option<u32>,
        size: Option<u64>,
        _atime: Option<TimeOrNow>,
        _mtime: Option<TimeOrNow>,
        _ctime: Option<SystemTime>,
        fh: Option<FileHandle>,
        _crtime: Option<SystemTime>,
        _chgtime: Option<SystemTime>,
        _bkuptime: Option<SystemTime>,
        _flags: Option<BsdFileFlags>,
        _kill_suid_gid: bool,
        reply: ReplyAttr,
    ) {
        if self.read_only {
            return reply.error(Errno::EROFS);
        }
        let Some(path) = self.path_for(u64::from(ino)) else {
            return reply.error(Errno::ENOENT);
        };
        // A truncate (open with O_TRUNC, or `> file`) is recorded on the handle
        // and applied on flush, so the whole file is not rewritten twice.
        if let Some(fh) = fh.map(u64::from) {
            let mut handles = self.handles.lock();
            if let Some(h) = handles.get_mut(&fh) {
                if let Some(n) = size {
                    h.truncate_to = Some(n);
                }
                return match self.vfs.stat(&path) {
                    Ok(e) => reply.attr(&TTL, &self.attr(&path, e.is_dir, size.unwrap_or(e.size), e.modified)),
                    Err(e) => reply.error(Self::errno(&e)),
                };
            }
        }
        if let Some(n) = size {
            // No handle: write the truncated content straight through.
            match self.vfs.read(&path, 0, Some(n)) {
                Ok(mut r) => {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    let _ = r.read_to_end(&mut buf);
                    let mut c = std::io::Cursor::new(buf.clone());
                    if let Err(e) = self.vfs.write(&path, &mut c, buf.len() as u64, &Cancel::new()) {
                        return reply.error(Self::errno(&e));
                    }
                    self.cache.invalidate(&path);
                }
                Err(e) => return reply.error(Self::errno(&e)),
            }
        }
        match self.vfs.stat(&path) {
            Ok(e) => reply.attr(&TTL, &self.attr(&path, e.is_dir, e.size, e.modified)),
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn readdir(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectory,
    ) {
        let Some(path) = self.path_for(u64::from(ino)) else {
            return reply.error(Errno::ENOENT);
        };
        let mut entries = vec![
            (u64::from(ino), FileType::Directory, String::from(".")),
            (
                self.path_for(u64::from(ino))
                    .and_then(|p| omni_vfs::parent(&p).to_string().into())
                    .and_then(|p| self.ino_of.lock().get(&p).copied())
                    .unwrap_or(ROOT_INO),
                FileType::Directory,
                String::from(".."),
            ),
        ];
        match self.vfs.list(&path) {
            Ok(list) => {
                for e in list {
                    let child = if path.is_empty() {
                        e.name.clone()
                    } else {
                        format!("{}/{}", path, e.name)
                    };
                    entries.push((
                        self.ino_for(&child),
                        if e.is_dir {
                            FileType::Directory
                        } else {
                            FileType::RegularFile
                        },
                        e.name,
                    ));
                }
            }
            Err(e) => return reply.error(Self::errno(&e)),
        }
        for (i, (ino, kind, name)) in entries.into_iter().enumerate().skip(offset as usize) {
            if reply.add(INodeNo(ino), (i + 1) as u64, kind, name) {
                break;
            }
        }
        reply.ok();
    }

    fn readdirplus(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectoryPlus,
    ) {
        let Some(path) = self.path_for(u64::from(ino)) else {
            return reply.error(Errno::ENOENT);
        };
        let Ok(list) = self.vfs.list(&path) else {
            return reply.error(Errno::EIO);
        };
        let mut items: Vec<(String, String, bool, u64, u64)> = Vec::new();
        items.push((".".to_string(), String::new(), true, 0u64, 0u64));
        for e in list {
            let child = if path.is_empty() {
                e.name.clone()
            } else {
                format!("{}/{}", path, e.name)
            };
            items.push((e.name, child, e.is_dir, e.size, e.modified));
        }
        for (i, (name, child, is_dir, size, mtime)) in
            items.into_iter().enumerate().skip(offset as usize)
        {
            let attr = self.attr(&child, is_dir, size, mtime);
            if reply.add(INodeNo(attr.ino.0), (i + 1) as u64, name, &TTL, &attr, Generation(0)) {
                break;
            }
        }
        reply.ok();
    }

    fn open(&self, _req: &Request, ino: INodeNo, flags: OpenFlags, _kill_suid_gid: bool, reply: ReplyOpen) {
        let Some(path) = self.path_for(u64::from(ino)) else {
            return reply.error(Errno::ENOENT);
        };
        let wants_write = !matches!(flags.0 & 0x3, 0); // O_RDONLY == 0
        if (wants_write || flags.0 & 0x200 != 0) && self.read_only {
            return reply.error(Errno::EROFS);
        }
        let fh = self.next_fh.fetch_add(1, Ordering::Relaxed);
        let mut h = Handle::new(path);
        if flags.0 & 0x200 != 0 {
            // O_TRUNC: start empty.
            h.truncate_to = Some(0);
        }
        self.handles.lock().insert(fh, h);
        let fopen = if self.read_only {
            FopenFlags::empty()
        } else {
            FopenFlags::FOPEN_DIRECT_IO
        };
        reply.opened(FileHandle(fh), fopen);
    }

    fn read(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyData,
    ) {
        let Some(path) = self.path_for(u64::from(ino)) else {
            return reply.error(Errno::ENOENT);
        };
        let mut buf = vec![0u8; size as usize];
        let vfs = self.vfs.clone();
        let fetch_path = path.clone();
        let out = self.cache.read_range(&path, offset, &mut buf, move |off, len| {
            let mut r = vfs.read(&fetch_path, off, Some(len))?;
            use std::io::Read;
            let mut v = Vec::new();
            r.read_to_end(&mut v)?;
            Ok(v)
        });
        match out {
            Ok(n) => reply.data(&buf[..n]),
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn write(
        &self,
        _req: &Request,
        ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        data: &[u8],
        _write_flags: WriteFlags,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyWrite,
    ) {
        if self.read_only {
            return reply.error(Errno::EROFS);
        }
        let fh = u64::from(fh);
        {
            let mut handles = self.handles.lock();
            let Some(h) = handles.get_mut(&fh) else {
                return reply.error(Errno::EBADF);
            };
            h.dirty.push((offset, data.to_vec()));
            h.written_total += data.len() as u64;
            // Coalesce overlapping writes for the same offset so a stream of
            // small writes does not grow the buffer without bound.
            if h.dirty.len() > 256 {
                let (path, data) = {
                    let h = h;
                    let path = h.path.clone();
                    let base = self
                        .vfs
                        .read(&path, 0, None)
                        .ok()
                        .map(|mut r| {
                            use std::io::Read;
                            let mut v = Vec::new();
                            let _ = r.read_to_end(&mut v);
                            v
                        })
                        .unwrap_or_default();
                    let data = h.assemble(base);
                    (path, data)
                };
                let mut c = std::io::Cursor::new(data.clone());
                if let Err(e) = self.vfs.write(&path, &mut c, data.len() as u64, &Cancel::new()) {
                    return reply.error(Self::errno(&e));
                }
                handles.get_mut(&fh).unwrap().dirty.clear();
                self.cache.invalidate(&path);
            }
        }
        // Keep the cache coherent while the handle is open.
        if let Some(p) = self.path_for(u64::from(ino)) {
            self.cache.update(&p, offset, data);
        }
        reply.written(data.len() as u32);
    }

    fn flush(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, _lock_owner: LockOwner, reply: ReplyEmpty) {
        match self.flush_handle(u64::from(fh)) {
            Ok(_) => reply.ok(),
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn fsync(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, _datasync: bool, reply: ReplyEmpty) {
        match self.flush_handle(u64::from(fh)) {
            Ok(_) => reply.ok(),
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn release(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        let fh = u64::from(fh);
        let r = self.flush_handle(fh);
        self.handles.lock().remove(&fh);
        match r {
            Ok(_) => reply.ok(),
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn create(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        _mode: u32,
        _umask: u32,
        flags: i32,
        _kill_suid_gid: bool,
        _owner: fuser::Owner,
        reply: ReplyCreate,
    ) {
        if self.read_only {
            return reply.error(Errno::EROFS);
        }
        let Some(parent_path) = self.path_for(u64::from(parent)) else {
            return reply.error(Errno::ENOENT);
        };
        let name = name.to_string_lossy().to_string();
        let path = if parent_path.is_empty() {
            name
        } else {
            format!("{parent_path}/{name}")
        };
        let mut empty: &[u8] = &[];
        match self.vfs.write(&path, &mut empty, 0, &Cancel::new()) {
            Ok(e) => {
                let attr = self.attr(&path, false, e.size, e.modified);
                let fh = self.next_fh.fetch_add(1, Ordering::Relaxed);
                let mut h = Handle::new(path.clone());
                if flags & 0x200 != 0 {
                    h.truncate_to = Some(0);
                }
                self.handles.lock().insert(fh, h);
                reply.created(&TTL, &attr, Generation(0), FileHandle(fh), FopenFlags::FOPEN_DIRECT_IO);
            }
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn mkdir(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        _mode: u32,
        _umask: u32,
        _kill_suid_gid: fuser::Owner,
        reply: ReplyEntry,
    ) {
        if self.read_only {
            return reply.error(Errno::EROFS);
        }
        let Some(parent_path) = self.path_for(u64::from(parent)) else {
            return reply.error(Errno::ENOENT);
        };
        let name = name.to_string_lossy().to_string();
        let path = if parent_path.is_empty() {
            name
        } else {
            format!("{parent_path}/{name}")
        };
        match self.vfs.create_dir(&path) {
            Ok(_) => reply.entry(&TTL, &self.attr(&path, true, 0, 0), Generation(0)),
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn unlink(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        self.remove(parent, name, reply);
    }

    fn rmdir(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        self.remove(parent, name, reply);
    }

    fn rename(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        newparent: INodeNo,
        newname: &OsStr,
        _flags: fuser::RenameFlags,
        _kill_suid_gid: Option<fuser::Owner>,
        reply: ReplyEmpty,
    ) {
        if self.read_only {
            return reply.error(Errno::EROFS);
        }
        let (Some(from_parent), Some(to_parent)) = (
            self.path_for(u64::from(parent)),
            self.path_for(u64::from(newparent)),
        ) else {
            return reply.error(Errno::ENOENT);
        };
        let from = join(&from_parent, &name.to_string_lossy());
        let to = join(&to_parent, &newname.to_string_lossy());
        match self.vfs.rename(&from, &to) {
            Ok(_) => {
                self.cache.invalidate(&from);
                self.cache.invalidate(&to);
                // Drop the cached inode so a later lookup gets a fresh one.
                self.ino_of.lock().remove(&from);
                reply.ok();
            }
            Err(e) => reply.error(Self::errno(&e)),
        }
    }

    fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
        match self.vfs.space() {
            Ok(Some(s)) => {
                let block = 4096u32;
                reply.statfs(
                    s.total / block as u64,
                    s.free / block as u64,
                    s.free / block as u64,
                    0,
                    0,
                    block,
                    255,
                    block,
                );
            }
            _ => {
                // A backend with no quota still needs a plausible answer, or
                // `df` and every file manager reports 0 bytes free.
                let block = 4096u32;
                let total = 1u64 << 40;
                reply.statfs(total / block as u64, total / block as u64, total / block as u64, 0, 0, block, 255, block);
            }
        }
    }

    fn access(&self, _req: &Request, _ino: INodeNo, _mask: fuser::AccessFlags, reply: ReplyEmpty) {
        reply.ok();
    }
}

impl FuseFs {
    fn remove(&self, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        if self.read_only {
            return reply.error(Errno::EROFS);
        }
        let Some(parent_path) = self.path_for(u64::from(parent)) else {
            return reply.error(Errno::ENOENT);
        };
        let path = join(&parent_path, &name.to_string_lossy());
        match self.vfs.delete(&path) {
            Ok(_) => {
                self.cache.invalidate(&path);
                self.ino_of.lock().remove(&path);
                reply.ok();
            }
            Err(e) => reply.error(Self::errno(&e)),
        }
    }
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

/// Mount options that work on Linux and macOS.
pub fn mount_options(fs_name: &str, read_only: bool, allow_other: bool) -> Config {
    let mut cfg = Config::default();
    let mut opts = vec![
        MountOption::FSName(fs_name.to_string()),
        MountOption::AutoUnmount,
        MountOption::DefaultPermissions,
    ];
    if read_only {
        opts.push(MountOption::RO);
    } else {
        opts.push(MountOption::RW);
    }
    // fuser 0.19 expresses `allow_other` through the session ACL, not a mount
    // option. AutoUnmount requires a non-Owner ACL, so with the default owner
    // ACL it must be dropped or the mount fails.
    if allow_other {
        cfg.acl = SessionACL::All;
    } else {
        cfg.acl = SessionACL::Owner;
        opts.retain(|o| *o != MountOption::AutoUnmount);
    }
    cfg.mount_options = opts;
    cfg.n_threads = Some(4);
    cfg.clone_fd = cfg!(target_os = "linux");
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;
    use omni_vfs::MemoryProvider;
    use std::io::Cursor;

    fn fs() -> (FuseFs, Arc<MemoryProvider>) {
        let m = Arc::new(MemoryProvider::new("m"));
        let data = b"hello world".to_vec();
        m.write("a.txt", &mut Cursor::new(data.clone()), data.len() as u64, &Cancel::new())
            .unwrap();
        m.create_dir("docs").unwrap();
        (FuseFs::new(m.clone(), false, 1024 * 1024), m)
    }

    #[test]
    fn inode_numbers_are_stable_and_unique() {
        let (f, _) = fs();
        let a = f.ino_for("x");
        let b = f.ino_for("x");
        let c = f.ino_for("y");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(f.path_for(a), Some("x".to_string()));
        assert_eq!(f.path_for(ROOT_INO), Some(String::new()));
    }

    #[test]
    fn root_is_inode_one() {
        let (f, _) = fs();
        assert_eq!(f.ino_for(""), ROOT_INO);
    }

    #[test]
    fn error_mapping_matches_what_programs_expect() {
        use omni_core::Error as E;
        assert_eq!(FuseFs::errno(&E::NotFound("x".into())), Errno::ENOENT);
        assert_eq!(FuseFs::errno(&E::Exists("x".into())), Errno::EEXIST);
        assert_eq!(FuseFs::errno(&E::Auth("x".into())), Errno::EACCES);
        assert_eq!(FuseFs::errno(&E::Cancelled), Errno::EINTR);
        assert_eq!(FuseFs::errno(&E::Quota("x".into())), Errno::EDQUOT);
        assert_eq!(
            FuseFs::errno(&E::unsupported("s3", "op")),
            Errno::ENOSYS
        );
    }

    #[test]
    fn file_attributes_report_size_and_kind() {
        let (f, _) = fs();
        let attr = f.attr("a.txt", false, 11, 1_700_000_000);
        assert_eq!(attr.size, 11);
        assert_eq!(attr.kind, FileType::RegularFile);
        assert_eq!(attr.perm, 0o644);
        let dir = f.attr("docs", true, 0, 0);
        assert_eq!(dir.kind, FileType::Directory);
        assert_eq!(dir.perm, 0o755);
    }

    #[test]
    fn read_only_filesystems_advertise_read_only_permissions() {
        let m = Arc::new(MemoryProvider::new("m"));
        let f = FuseFs::new(m, true, 1024);
        assert_eq!(f.attr("x", false, 1, 0).perm, 0o444);
    }

    #[test]
    fn a_handle_applies_writes_over_the_base_content() {
        let mut h = Handle::new("f".into());
        h.dirty.push((2, b"XX".to_vec()));
        assert_eq!(h.assemble(b"abcdef".to_vec()), b"abXXef");
    }

    #[test]
    fn a_handle_can_grow_a_file() {
        let mut h = Handle::new("f".into());
        h.dirty.push((6, b"gh".to_vec()));
        assert_eq!(h.assemble(b"abcdef".to_vec()), b"abcdefgh");
    }

    #[test]
    fn truncation_shrinks_and_extends() {
        let shrunk = Handle::new("f".into());
        let mut h = shrunk;
        h.truncate_to = Some(3);
        assert_eq!(h.assemble(b"abcdef".to_vec()), b"abc");

        let mut h2 = Handle::new("f".into());
        h2.truncate_to = Some(8);
        assert_eq!(h2.assemble(b"abc".to_vec()), b"abc\0\0\0\0\0");
    }

    #[test]
    fn mount_options_are_valid_for_the_platform() {
        let cfg = mount_options("OmniDrive", false, false);
        assert!(cfg.mount_options.contains(&MountOption::RW));
        assert!(cfg.mount_options.contains(&MountOption::FSName("OmniDrive".into())));
        // AutoUnmount requires a non-Owner ACL; with the default owner ACL it
        // must be dropped or the mount fails.
        if cfg.acl == SessionACL::Owner {
            assert!(!cfg.mount_options.contains(&MountOption::AutoUnmount));
        }
        let ro = mount_options("x", true, true);
        assert!(ro.mount_options.contains(&MountOption::RO));
        assert_eq!(ro.acl, SessionACL::All);
    }

    #[test]
    fn path_joining() {
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("a/b", "c"), "a/b/c");
    }
}
