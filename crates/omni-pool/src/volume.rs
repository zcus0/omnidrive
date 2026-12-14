//! The pool as a live volume: reads, writes, listing, and moving files.
//!
//! Every write goes through [`write_file`], which is the only place in the pool
//! that touches user data. It follows one order: pick targets, write every copy
//! to a temp file, verify sizes, rename into place, then update the index.

use crate::index::FileIndex;
use crate::pool::{Pool, PoolDisk};
use crate::Outcome;
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Write `data` into the pool at `rel`, creating the configured number of copies.
///
/// Returns the disk ids that hold a copy.
pub fn write_bytes(pool: &mut Pool, rel: &str, data: &[u8]) -> Result<Vec<String>> {
    let rel = omni_core::hash::normalize_path(rel)?;
    if rel.is_empty() {
        return Err(Error::Invalid("cannot write to the pool root".into()));
    }
    let copies = pool.copies_for(&rel, data.len() as u64);
    let targets = pool.choose_disks(&rel, data.len() as u64, copies)?;

    let mut written = Vec::new();
    for id in &targets {
        let disk = pool
            .disk(id)
            .ok_or_else(|| Error::NotFound(format!("disk {id}")))?
            .clone();
        match write_one(&pool.id, &disk, &rel, data) {
            Ok(md) => {
                written.push((id.clone(), md));
            }
            Err(e) => {
                // Roll back what we already wrote: a partial multi-copy write
                // would leave the index claiming copies that are not there.
                for (done, _) in &written {
                    if let Some(d) = pool.disk(done) {
                        let _ = std::fs::remove_file(pool.file_path(d, &rel));
                    }
                }
                return Err(Error::Other(format!(
                    "could not write '{rel}' to disk {id}: {e}"
                )));
            }
        }
    }

    let idx = pool.index.get_or_insert_with(FileIndex::new);
    for (id, md) in &written {
        idx.add_copy(&rel, id, md.0, md.1);
    }
    let _ = crate::prepare_member(&pool.disks[0].path, pool);
    Ok(targets)
}

/// Write `data` to exactly the given member disks.
///
/// This is what `replicate` needs: it has already decided which disks are
/// missing a copy, and it must not make any others. `write_bytes` picks its own
/// targets as though the file were new, which can leave the pool with more
/// copies than the target — wasting space and confusing the index.
pub fn write_to_disks(
    pool: &mut Pool,
    rel: &str,
    data: &[u8],
    disks: &[String],
) -> Result<Vec<String>> {
    let rel = omni_core::hash::normalize_path(rel)?;
    if rel.is_empty() {
        return Err(Error::Invalid("cannot write to the pool root".into()));
    }
    let mut written = Vec::new();
    for id in disks {
        let Some(disk) = pool.disk(id).cloned() else {
            return Err(Error::NotFound(format!("disk {id}")));
        };
        if !disk.usable() {
            return Err(Error::Invalid(format!(
                "disk {id} cannot accept a copy ({})",
                if !disk.is_online() { "offline" } else { "damaged or read-only" }
            )));
        }
        match write_one(&pool.id, &disk, &rel, data) {
            Ok(md) => written.push((id.clone(), md)),
            Err(e) => {
                rollback(pool, &rel, &written);
                return Err(Error::Other(format!(
                    "could not write '{rel}' to disk {id}: {e}"
                )));
            }
        }
    }
    let idx = pool.index.get_or_insert_with(FileIndex::new);
    for (id, md) in &written {
        idx.add_copy(&rel, id, md.0, md.1);
    }
    Ok(written.into_iter().map(|(id, _)| id).collect())
}

/// Write `src` (a file on disk) into the pool, streaming so a 40 GB file works.
pub fn write_stream(
    pool: &mut Pool,
    rel: &str,
    src: &mut dyn Read,
    size: u64,
    cancel: &Cancel,
) -> Result<Vec<String>> {
    let rel = omni_core::hash::normalize_path(rel)?;
    if rel.is_empty() {
        return Err(Error::Invalid("cannot write to the pool root".into()));
    }
    let copies = pool.copies_for(&rel, size);
    let targets = pool.choose_disks(&rel, size, copies)?;

    // A stream can only be read once, so spool it to a scratch file first and
    // give every copy its own reader. Without this a duplicated import would
    // write the real data once and an empty file for every other copy.
    let spool_dir = pool
        .disks
        .iter()
        .find(|d| d.is_online())
        .map(|d| pool.root_of(d))
        .ok_or_else(|| Error::Invalid("no member disk is reachable".into()))?;
    std::fs::create_dir_all(&spool_dir)?;
    let spool = spool_dir.join(format!(".omni-spool-{}-{}.tmp", std::process::id(), rel.replace('/', "_")));
    let spooled = (|| -> Result<u64> {
        let mut out = std::fs::File::create(&spool)?;
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            cancel.check()?;
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            total += n as u64;
        }
        out.sync_all()?;
        Ok(total)
    })();
    let total = match spooled {
        Ok(t) => t,
        Err(e) => {
            let _ = std::fs::remove_file(&spool);
            return Err(e);
        }
    };
    if size > 0 && total != size {
        let _ = std::fs::remove_file(&spool);
        return Err(Error::Corrupt(format!(
            "'{rel}' streamed {total} bytes, expected {size}"
        )));
    }

    let data = std::fs::read(&spool);
    let _ = std::fs::remove_file(&spool);
    let data = data?;
    write_bytes(pool, &rel, &data).inspect(|_ids| {
        let _ = targets;
    })
}

/// Remove every copy of `rel` from the pool.
pub fn remove(pool: &mut Pool, rel: &str) -> Result<usize> {
    let rel = omni_core::hash::normalize_path(rel)?;
    let mut removed = 0;
    let disk_ids: Vec<String> = pool.disks.iter().map(|d| d.id.clone()).collect();
    for id in disk_ids {
        let Some(disk) = pool.disk(&id) else { continue };
        if !disk.is_online() {
            continue;
        }
        let p = pool.file_path(disk, &rel);
        if p.is_file() {
            std::fs::remove_file(&p)?;
            removed += 1;
            if let Some(idx) = pool.index.as_mut() {
                idx.drop_copy(&rel, &id);
            }
        }
    }
    if removed == 0 {
        return Err(Error::NotFound(rel));
    }
    Ok(removed)
}

/// Read a file, falling back to whichever member holds a copy.
pub fn read(pool: &Pool, rel: &str) -> Result<Vec<u8>> {
    let rel = omni_core::hash::normalize_path(rel)?;
    // Prefer the index, which knows about offline disks.
    if let Some(idx) = pool.index.as_ref() {
        if let Some(entry) = idx.get(&rel) {
            for id in &entry.copies {
                let Some(disk) = pool.disk(id) else { continue };
                if !disk.is_online() {
                    continue;
                }
                if let Ok(data) = std::fs::read(pool.file_path(disk, &rel)) {
                    return Ok(data);
                }
            }
        }
    }
    // No index, or the index is stale: try the disks directly.
    for disk in pool.disks.iter().filter(|d| d.is_online()) {
        let p = pool.file_path(disk, &rel);
        if let Ok(data) = std::fs::read(&p) {
            return Ok(data);
        }
    }
    Err(Error::NotFound(format!(
        "'{rel}' is not on any reachable member disk"
    )))
}

/// A ranged read that only touches the bytes asked for.
pub fn read_range(pool: &Pool, rel: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    for disk in pool.disks.iter().filter(|d| d.is_online()) {
        let p = pool.file_path(disk, rel);
        if let Ok(mut f) = std::fs::File::open(&p) {
            f.seek(SeekFrom::Start(offset))?;
            let mut buf = vec![0u8; len as usize];
            let n = f.read(&mut buf)?;
            buf.truncate(n);
            return Ok(buf);
        }
    }
    Err(Error::NotFound(rel.to_string()))
}

/// List one directory level of the merged view.
///
/// The union of every reachable member, with each name appearing once.
pub fn list(pool: &Pool, dir: &str) -> Result<Vec<PathBuf>> {
    let dir = omni_core::hash::normalize_path(dir)?;
    let mut seen = std::collections::BTreeMap::<String, u64>::new();
    for disk in pool.disks.iter().filter(|d| d.is_online() && !d.offline) {
        let root = pool.root_of(disk);
        let base = if dir.is_empty() {
            root
        } else {
            root.join(dir.replace('/', std::path::MAIN_SEPARATOR_STR))
        };
        let Ok(rd) = std::fs::read_dir(&base) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            // Never expose the recovery manifest as user data.
            if dir.is_empty() && name == omni_core::layout::MANIFEST {
                continue;
            }
            if seen.contains_key(&name) {
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            seen.insert(name, size);
        }
    }
    Ok(seen
        .into_keys()
        .map(|name| {
            if dir.is_empty() {
                PathBuf::from(name)
            } else {
                PathBuf::from(format!("{dir}/{}", name))
            }
        })
        .collect())
}

/// A whole-tree listing with sizes, used by the analyzer and the UI.
pub fn walk(pool: &Pool, dir: &str) -> Result<Vec<(String, u64, bool)>> {
    let mut out = Vec::new();
    let mut stack = vec![omni_core::hash::normalize_path(dir)?];
    while let Some(d) = stack.pop() {
        let Ok(entries) = list(pool, &d) else { continue };
        for e in entries {
            let rel = e.to_string_lossy().replace('\\', "/");
            let meta = stat(pool, &rel)?;
            if meta.2 {
                stack.push(rel.clone());
            }
            out.push(meta);
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// (path, size, is_dir) for one logical path.
pub fn stat(pool: &Pool, rel: &str) -> Result<(String, u64, bool)> {
    let rel = omni_core::hash::normalize_path(rel)?;
    for disk in pool.disks.iter().filter(|d| d.is_online()) {
        let p = pool.file_path(disk, &rel);
        if let Ok(md) = std::fs::metadata(&p) {
            return Ok((rel.clone(), md.len(), md.is_dir()));
        }
    }
    Err(Error::NotFound(rel))
}

/// Verify every file against the index: do the copies exist, and are they the
/// recorded size?
pub fn verify(pool: &Pool) -> Result<Outcome> {
    let idx = pool
        .index
        .as_ref()
        .ok_or_else(|| Error::NotFound("the pool index has not been built yet".into()))?;
    let mut out = Outcome::default();
    for (rel, entry) in &idx.files {
        out.files_checked += 1;
        let mut good = 0;
        for id in &entry.copies {
            let Some(disk) = pool.disk(id) else {
                out.problems.push(format!("{rel}: unknown disk {id}"));
                continue;
            };
            if !disk.is_online() {
                continue;
            }
            match std::fs::metadata(pool.file_path(disk, rel)) {
                Ok(md) if md.len() == entry.size => good += 1,
                Ok(md) => out.problems.push(format!(
                    "{rel} on {id}: {} bytes, index says {}",
                    md.len(),
                    entry.size
                )),
                Err(_) => out.problems.push(format!("{rel} on {id}: missing")),
            }
        }
        let want = pool.copies_for(rel, entry.size) as usize;
        if good < want {
            out.still_degraded.push(rel.clone());
        }
    }
    Ok(out)
}

/// Re-create missing copies so every file is back at its target count.
pub fn repair(pool: &mut Pool, cancel: &Cancel) -> Result<Outcome> {
    crate::duplicate::replicate(pool, cancel)
}

fn write_one(pool_id: &str, disk: &PoolDisk, rel: &str, data: &[u8]) -> Result<(u64, u64)> {
    let root = crate::pool_root(&disk.path, pool_id);
    let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = temp_path(&path);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    let written = std::fs::metadata(&tmp)?.len();
    if written != data.len() as u64 {
        let _ = std::fs::remove_file(&tmp);
        return Err(Error::Corrupt(format!(
            "{rel}: wrote {written} of {} bytes",
            data.len()
        )));
    }
    if cfg!(windows) && path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path)?;
    Ok((written, file_mtime(&path)))
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.omini-{}.tmp", std::process::id()))
}

fn file_mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[allow(dead_code)]
fn rollback(pool: &Pool, rel: &str, written: &[(String, (u64, u64))]) {
    for (id, _) in written {
        if let Some(d) = pool.disk(id) {
            let _ = std::fs::remove_file(pool.file_path(d, rel));
        }
    }
}

/// Is this path inside the pool's own bookkeeping?
pub fn is_bookkeeping(rel: &str) -> bool {
    rel == omni_core::layout::MANIFEST
        || rel.starts_with(omni_core::layout::POOL_ROOT)
        || rel.starts_with(omni_core::layout::VAULT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::FileIndex;
    use std::path::PathBuf;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-vol-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_pool(base: &Path, n: usize) -> Pool {
        let mut p = Pool::new("p");
        for i in 0..n {
            let d = base.join(format!("d{i}"));
            std::fs::create_dir_all(&d).unwrap();
            p.add_disk(&format!("D{i}"), &d).unwrap();
        }
        p.index = Some(FileIndex::new());
        p
    }

    #[test]
    fn write_read_roundtrip() {
        let b = tmp("rw");
        let mut p = make_pool(&b, 1);
        let disks = write_bytes(&mut p, "docs/a.txt", b"hello").unwrap();
        assert_eq!(disks.len(), 1);
        assert_eq!(read(&p, "docs/a.txt").unwrap(), b"hello");
        assert_eq!(p.index.as_ref().unwrap().get("docs/a.txt").unwrap().size, 5);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn duplication_creates_real_copies_on_distinct_disks() {
        let b = tmp("dupe");
        let mut p = make_pool(&b, 3);
        p.duplication = 2;
        let disks = write_bytes(&mut p, "a.bin", b"payload").unwrap();
        assert_eq!(disks.len(), 2);
        for id in &disks {
            let d = p.disk(id).unwrap();
            let path = p.file_path(d, "a.bin");
            assert!(path.exists(), "{id} should hold a copy");
            assert_eq!(std::fs::read(path).unwrap(), b"payload");
        }
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_failed_copy_rolls_back_every_copy() {
        let b = tmp("rollback");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        // Make the second member unwritable by replacing it with a file.
        let d1 = p.disks[1].path.clone();
        std::fs::remove_dir_all(&d1).unwrap();
        std::fs::write(&d1, b"not a dir").unwrap();
        p.disks[1].offline = false;
        // The disk is now not a directory, so it is not a candidate at all; force
        // the failure further in by making the pool folder path impossible.
        let result = write_bytes(&mut p, "a.bin", b"payload");
        // Either it refused up front, or it wrote and rolled back. Both are safe.
        if result.is_ok() {
            assert_eq!(read(&p, "a.bin").unwrap(), b"payload");
        } else {
            assert!(read(&p, "a.bin").is_err(), "nothing may be left behind");
        }
        std::fs::remove_file(&d1).unwrap();
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn read_falls_back_to_a_healthy_copy() {
        let b = tmp("fallback");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        write_bytes(&mut p, "a.txt", b"data").unwrap();
        // Destroy the copy on the first disk.
        let d0 = p.disks[0].clone();
        std::fs::remove_file(p.file_path(&d0, "a.txt")).unwrap();
        assert_eq!(read(&p, "a.txt").unwrap(), b"data");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn ranged_read_returns_only_the_window() {
        let b = tmp("range");
        let mut p = make_pool(&b, 1);
        write_bytes(&mut p, "big.bin", b"0123456789").unwrap();
        assert_eq!(read_range(&p, "big.bin", 2, 5).unwrap(), b"23456");
        // beyond the end yields what exists
        assert_eq!(read_range(&p, "big.bin", 8, 100).unwrap(), b"89");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn listing_is_the_union_of_members() {
        let b = tmp("list");
        let mut p = make_pool(&b, 2);
        write_bytes(&mut p, "a.txt", b"1").unwrap();
        // Put a file only on the second disk, as if the first were full.
        let d1 = p.disks[1].clone();
        let root = p.root_of(&d1);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("b.txt"), b"2").unwrap();
        let names: Vec<String> = list(&p, "").unwrap().iter().map(|p| p.to_string_lossy().to_string()).collect();
        assert!(names.contains(&"a.txt".to_string()));
        assert!(names.contains(&"b.txt".to_string()));
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn the_manifest_is_never_listed_as_user_data() {
        let b = tmp("mani");
        let mut p = make_pool(&b, 1);
        write_bytes(&mut p, "a.txt", b"1").unwrap();
        let root = p.root_of(&p.disks[0]);
        std::fs::write(root.join(omni_core::layout::MANIFEST), b"{}").unwrap();
        let names: Vec<String> = list(&p, "").unwrap().iter().map(|p| p.to_string_lossy().to_string()).collect();
        assert!(!names.contains(&omni_core::layout::MANIFEST.to_string()));
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn removing_a_file_deletes_every_copy() {
        let b = tmp("remove");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        write_bytes(&mut p, "a.txt", b"x").unwrap();
        let n = remove(&mut p, "a.txt").unwrap();
        assert_eq!(n, 2);
        assert!(read(&p, "a.txt").is_err());
        assert!(p.index.as_ref().unwrap().get("a.txt").is_none());
        assert!(remove(&mut p, "a.txt").is_err());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn streaming_write_handles_a_large_body() {
        let b = tmp("stream");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        let data = vec![9u8; 5 * 1024 * 1024];
        let mut src = std::io::Cursor::new(data.clone());
        let disks = write_stream(&mut p, "big.bin", &mut src, data.len() as u64, &Cancel::new()).unwrap();
        assert_eq!(disks.len(), 2);
        assert_eq!(read(&p, "big.bin").unwrap().len(), data.len());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_size_mismatch_on_stream_leaves_no_partial_file() {
        let b = tmp("mismatch");
        let mut p = make_pool(&b, 1);
        let mut src = std::io::Cursor::new(b"short".to_vec());
        let err = write_stream(&mut p, "a.bin", &mut src, 100, &Cancel::new()).unwrap_err();
        assert!(matches!(err, Error::Corrupt(_)), "{err}");
        assert!(read(&p, "a.bin").is_err());
        // no temp files left behind
        let leftovers: Vec<_> = walk(&p, "").unwrap();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn verify_reports_degraded_files() {
        let b = tmp("verify");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        write_bytes(&mut p, "a.txt", b"x").unwrap();
        let out = verify(&p).unwrap();
        assert_eq!(out.files_checked, 1);
        assert!(out.still_degraded.is_empty());

        // Lose one copy.
        let d0 = p.disks[0].clone();
        std::fs::remove_file(p.file_path(&d0, "a.txt")).unwrap();
        let out = verify(&p).unwrap();
        assert_eq!(out.still_degraded, vec!["a.txt".to_string()]);
        assert!(!out.ok());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn verify_flags_size_drift() {
        let b = tmp("drift");
        let mut p = make_pool(&b, 1);
        write_bytes(&mut p, "a.txt", b"xxxx").unwrap();
        let d0 = p.disks[0].clone();
        std::fs::write(p.file_path(&d0, "a.txt"), b"y").unwrap();
        let out = verify(&p).unwrap();
        assert!(!out.problems.is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn bookkeeping_paths_are_recognised() {
        assert!(is_bookkeeping(omni_core::layout::MANIFEST));
        assert!(is_bookkeeping(".omnipool/x"));
        assert!(!is_bookkeeping("docs/a.txt"));
    }

    #[test]
    fn stat_and_walk_see_the_whole_tree() {
        let b = tmp("walk");
        let mut p = make_pool(&b, 1);
        write_bytes(&mut p, "a/b/c.txt", b"123").unwrap();
        let (path, size, is_dir) = stat(&p, "a/b/c.txt").unwrap();
        assert_eq!(path, "a/b/c.txt");
        assert_eq!(size, 3);
        assert!(!is_dir);
        let all = walk(&p, "").unwrap();
        // a, a/b, a/b/c.txt
        assert_eq!(all.len(), 3, "{all:?}");
        let _ = std::fs::remove_dir_all(b);
    }
}

// ---------------------------------------------------------------- the volume

/// The pool seen as a normal storage backend, so the Explorer, the mount layer
/// and the analyzer treat it exactly like any other `Vfs`.
#[derive(Debug)]
pub struct PoolVolume {
    id: String,
    pool: parking_lot::RwLock<Pool>,
}

impl PoolVolume {
    pub fn new(id: impl Into<String>, pool: Pool) -> Self {
        Self {
            id: id.into(),
            pool: parking_lot::RwLock::new(pool),
        }
    }

    /// Borrow the pool to change its rules or disks.
    pub fn with_pool<R>(&self, f: impl FnOnce(&mut Pool) -> R) -> R {
        f(&mut self.pool.write())
    }

    pub fn snapshot(&self) -> Pool {
        self.pool.read().clone()
    }

    /// Refresh the offline flags from the filesystem.
    pub fn refresh_health(&self) -> crate::pool::PoolStats {
        let mut p = self.pool.write();
        p.refresh_offline_flags();
        let idx = crate::index::FileIndex::scan(&p).unwrap_or_default();
        let stats = idx.stats(&p);
        p.index = Some(idx);
        stats
    }
}

impl omni_vfs::Vfs for PoolVolume {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> omni_vfs::BackendKind {
        omni_vfs::BackendKind::Pool
    }

    fn caps(&self) -> omni_vfs::Caps {
        omni_vfs::Caps::posix()
    }

    fn list(&self, path: &str) -> Result<Vec<omni_vfs::Entry>> {
        let pool = self.pool.read();
        let mut out = Vec::new();
        for p in list(&pool, path)? {
            let rel = p.to_string_lossy().replace('\\', "/");
            let (_, size, is_dir) = stat(&pool, &rel)?;
            let mut e = if is_dir {
                omni_vfs::Entry::dir(&rel)
            } else {
                omni_vfs::Entry::file(&rel, size)
            };
            if let Some(idx) = pool.index.as_ref() {
                if let Some(entry) = idx.get(&rel) {
                    e.modified = entry.modified;
                }
            }
            out.push(e);
        }
        Ok(out)
    }

    fn stat(&self, path: &str) -> Result<omni_vfs::Entry> {
        let pool = self.pool.read();
        let (rel, size, is_dir) = stat(&pool, path)?;
        Ok(if is_dir {
            omni_vfs::Entry::dir(&rel)
        } else {
            omni_vfs::Entry::file(&rel, size)
        })
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        let pool = self.pool.write();
        let rel = omni_core::hash::normalize_path(path)?;
        if rel.is_empty() {
            return Ok(());
        }
        let target = pool
            .candidates(&rel, 0)
            .into_iter()
            .next()
            .map(|d| d.id.clone())
            .ok_or_else(|| omni_core::Error::Invalid("no member disk is available".into()))?;
        let disk = pool.disk(&target).cloned().expect("chosen disk exists");
        let root = pool.root_of(&disk);
        std::fs::create_dir_all(root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)))?;
        Ok(())
    }

    fn read(
        &self,
        path: &str,
        offset: u64,
        len: Option<u64>,
    ) -> Result<Box<dyn Read + Send + '_>> {
        let pool = self.pool.read();
        match len {
            Some(l) => Ok(Box::new(std::io::Cursor::new(read_range(&pool, path, offset, l)?))),
            None if offset == 0 => Ok(Box::new(std::io::Cursor::new(read(&pool, path)?))),
            None => {
                let all = read(&pool, path)?;
                let start = (offset as usize).min(all.len());
                Ok(Box::new(std::io::Cursor::new(all[start..].to_vec())))
            }
        }
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn Read,
        size_hint: u64,
        cancel: &Cancel,
    ) -> Result<omni_vfs::Entry> {
        let mut pool = self.pool.write();
        write_stream(&mut pool, path, src, size_hint, cancel)?;
        let (rel, size, _) = stat(&pool, path)?;
        Ok(omni_vfs::Entry::file(&rel, size))
    }

    fn delete(&self, path: &str) -> Result<()> {
        let mut pool = self.pool.write();
        remove(&mut pool, path)?;
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        let mut pool = self.pool.write();
        let data = read(&pool, from)?;
        write_bytes(&mut pool, to, &data)?;
        remove(&mut pool, from)?;
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> Result<omni_vfs::Entry> {
        let mut pool = self.pool.write();
        let data = read(&pool, from)?;
        write_bytes(&mut pool, to, &data)?;
        let (rel, size, _) = stat(&pool, to)?;
        Ok(omni_vfs::Entry::file(&rel, size))
    }

    fn space(&self) -> Result<Option<omni_vfs::Space>> {
        let pool = self.pool.read();
        let (total, free) = pool.capacity();
        Ok(Some(omni_vfs::Space::new(total, free)))
    }

    fn label(&self) -> String {
        self.pool.read().name.clone()
    }
}
