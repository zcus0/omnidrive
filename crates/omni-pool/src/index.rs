//! The pool's file index: for every logical path, which disks hold a copy.
//!
//! The index is a cache over the real folders. If it is lost, [`FileIndex::scan`]
//! rebuilds it from the disks themselves, so a pool can always be recovered by
//! pointing at the members.

use crate::pool::Pool;
use omni_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One logical file and the copies that exist.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct IndexEntry {
    /// Relative path inside the pool.
    pub path: String,
    pub size: u64,
    pub modified: u64,
    /// Disk ids holding a copy.
    pub copies: Vec<String>,
    /// Set when a copy was found to be corrupt and removed.
    #[serde(default)]
    pub corrupt: Vec<String>,
}

impl IndexEntry {
    /// Is this file as safe as it should be?
    pub fn is_degraded(&self, want: u8) -> bool {
        (self.copies.len() as u8) < want
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileIndex {
    /// Bumped when the on-disk shape changes so an old index is rebuilt.
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default)]
    pub files: BTreeMap<String, IndexEntry>,
    #[serde(default)]
    pub built_unix: u64,
    /// Copies that exist on disks that are currently unreachable.
    #[serde(default)]
    pub offline_copies: BTreeMap<String, Vec<String>>,
}

fn version() -> u32 {
    2
}

impl FileIndex {
    pub fn new() -> Self {
        Self {
            version: version(),
            ..Default::default()
        }
    }

    /// Walk every member disk and rebuild the index from what is really there.
    ///
    /// This is the recovery path: a pool whose index is gone (or a pool restored
    /// from bare disks) becomes usable again by scanning.
    pub fn scan(pool: &Pool) -> Result<Self> {
        let mut idx = Self::new();
        idx.built_unix = omni_core::paths::now_unix();

        for disk in &pool.disks {
            if !disk.is_online() {
                continue;
            }
            let root = pool.root_of(disk);
            if !root.is_dir() {
                continue;
            }
            let mut stack = vec![root.clone()];
            while let Some(dir) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for e in rd.flatten() {
                    let Ok(md) = e.metadata() else { continue };
                    let p = e.path();
                    if md.is_dir() {
                        stack.push(p);
                        continue;
                    }
                    let name = p.file_name().map(|s| s.to_string_lossy().to_string());
                    if name.as_deref() == Some(omni_core::layout::MANIFEST) {
                        continue;
                    }
                    let Ok(rel) = p.strip_prefix(&root) else {
                        continue;
                    };
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    let modified = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let entry = idx.files.entry(rel.clone()).or_insert_with(|| IndexEntry {
                        path: rel.clone(),
                        size: md.len(),
                        modified,
                        copies: Vec::new(),
                        corrupt: Vec::new(),
                    });
                    // Two copies may differ in mtime; keep the newest.
                    if modified > entry.modified {
                        entry.modified = modified;
                    }
                    if !entry.copies.contains(&disk.id) {
                        entry.copies.push(disk.id.clone());
                    }
                }
            }
        }

        // Record copies on disks that are offline right now, so the UI can say
        // "this file exists but not here".
        for disk in &pool.disks {
            if disk.is_online() {
                continue;
            }
            if let Some(known) = pool.index.as_ref() {
                for (path, e) in &known.files {
                    if e.copies.contains(&disk.id) {
                        idx.offline_copies
                            .entry(path.clone())
                            .or_default()
                            .push(disk.id.clone());
                    }
                }
            }
        }
        Ok(idx)
    }

    /// Record that `disk` now holds `rel`.
    pub fn add_copy(&mut self, rel: &str, disk: &str, size: u64, modified: u64) {
        let e = self.files.entry(rel.to_string()).or_insert_with(|| IndexEntry {
            path: rel.to_string(),
            size,
            modified,
            copies: Vec::new(),
            corrupt: Vec::new(),
        });
        e.size = size;
        if modified > e.modified {
            e.modified = modified;
        }
        if !e.copies.iter().any(|d| d == disk) {
            e.copies.push(disk.to_string());
        }
    }

    /// Record that `disk` no longer holds `rel`. The file is dropped from the
    /// index when its last copy goes.
    pub fn drop_copy(&mut self, rel: &str, disk: &str) {
        if let Some(e) = self.files.get_mut(rel) {
            e.copies.retain(|d| d != disk);
            if e.copies.is_empty() {
                self.files.remove(rel);
            }
        }
    }

    pub fn get(&self, rel: &str) -> Option<&IndexEntry> {
        self.files.get(rel)
    }

    /// Files with fewer copies than they should have.
    pub fn degraded(&self, pool: &Pool) -> Vec<&IndexEntry> {
        self.files
            .values()
            .filter(|e| e.copies.len() < pool.copies_for(&e.path, e.size) as usize)
            .collect()
    }

    /// Disks that have gone missing since the index was built.
    pub fn missing_disks(&self, pool: &Pool) -> Vec<String> {
        let mut ids: Vec<String> = self
            .files
            .values()
            .flat_map(|e| e.copies.iter().cloned())
            .collect();
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .filter(|id| pool.disk(id).map(|d| !d.is_online()).unwrap_or(true))
            .collect()
    }

    pub fn stats(&self, pool: &Pool) -> crate::pool::PoolStats {
        let (capacity, free) = pool.capacity();
        let mut s = crate::pool::PoolStats {
            capacity,
            free,
            total_disks: pool.disks.len() as u32,
            healthy_disks: pool.disks.iter().filter(|d| d.usable()).count() as u32,
            ..Default::default()
        };
        let mut intact = 0u64;
        for e in self.files.values() {
            s.file_count += 1;
            s.unique_bytes += e.size;
            s.stored_bytes += e.size.saturating_mul(e.copies.len() as u64);
            let want = pool.copies_for(&e.path, e.size);
            if e.copies.len() < want as usize {
                s.degraded_files += 1;
                if want > e.copies.len() as u8 {
                    s.pending_bytes += e
                        .size
                        .saturating_mul((want as u64).saturating_sub(e.copies.len() as u64));
                }
            } else {
                intact += 1;
            }
        }
        let _ = intact;
        s
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Rebuild if this index is from an older schema.
    pub fn ensure_current(pool: &Pool) -> Result<Self> {
        match &pool.index {
            Some(idx) if idx.version == version() => Ok(idx.clone()),
            _ => Self::scan(pool),
        }
    }
}

/// Read a file's bytes from whichever member holds a readable copy.
pub fn read_any(pool: &Pool, rel: &str) -> Result<Vec<u8>> {
    let idx = pool.index.as_ref().ok_or_else(|| {
        Error::NotFound(format!("'{rel}' (the pool index has not been built yet)"))
    })?;
    let entry = idx
        .get(rel)
        .ok_or_else(|| Error::NotFound(rel.to_string()))?;
    for disk_id in &entry.copies {
        let Some(disk) = pool.disk(disk_id) else { continue };
        if !disk.is_online() {
            continue;
        }
        let p = pool.file_path(disk, rel);
        if let Ok(data) = std::fs::read(&p) {
            return Ok(data);
        }
    }
    Err(Error::NotFound(format!(
        "'{rel}' is in the index but no reachable copy could be read"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::{PoolDisk, PoolStore};
    use std::path::{Path, PathBuf};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-idx-{tag}-{}", std::process::id()));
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
        p
    }

    /// Put a file on a specific member, the way the pool would.
    fn plant(pool: &Pool, disk: usize, rel: &str, data: &[u8]) {
        let d = &pool.disks[disk];
        let root = pool.root_of(d);
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn scan_finds_every_copy_on_every_disk() {
        let b = tmp("scan");
        let p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"one");
        plant(&p, 1, "a.txt", b"one");
        plant(&p, 0, "sub/b.txt", b"two");
        let idx = FileIndex::scan(&p).unwrap();
        assert_eq!(idx.len(), 2);
        let a = idx.get("a.txt").unwrap();
        assert_eq!(a.copies.len(), 2);
        assert_eq!(a.size, 3);
        assert_eq!(idx.get("sub/b.txt").unwrap().copies.len(), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn scan_ignores_the_manifest_file() {
        let b = tmp("manifest");
        let p = make_pool(&b, 1);
        let root = p.root_of(&p.disks[0]);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(omni_core::layout::MANIFEST), b"{}").unwrap();
        plant(&p, 0, "real.txt", b"x");
        let idx = FileIndex::scan(&p).unwrap();
        assert_eq!(idx.len(), 1);
        assert!(idx.get("real.txt").is_some());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_pulled_disk_does_not_lose_the_pool() {
        let b = tmp("pulled");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "keep.txt", b"data");
        plant(&p, 1, "keep.txt", b"data");
        plant(&p, 1, "only-here.txt", b"x");
        p.index = Some(FileIndex::scan(&p).unwrap());
        // Pull disk 1 out of the machine.
        std::fs::remove_dir_all(b.join("d1")).unwrap();
        p.refresh_offline_flags();

        let idx = FileIndex::scan(&p).unwrap();
        // The file that had both copies still has the reachable one.
        assert_eq!(idx.get("keep.txt").unwrap().copies.len(), 1);
        // The single-copy file on the pulled disk is reported as offline.
        assert!(idx.offline_copies.contains_key("only-here.txt"));
        // And reading the surviving file works.
        assert_eq!(read_any(&p_with_index(&mut p, idx), "keep.txt").unwrap(), b"data");
        let _ = std::fs::remove_dir_all(b);
    }

    fn p_with_index(p: &mut Pool, idx: FileIndex) -> Pool {
        p.index = Some(idx);
        p.clone()
    }

    #[test]
    fn degraded_files_are_counted_against_the_target() {
        let b = tmp("degraded");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        plant(&p, 0, "a.txt", b"1");
        p.index = Some(FileIndex::scan(&p).unwrap());
        let s = p.index.as_ref().unwrap().stats(&p);
        assert_eq!(s.file_count, 1);
        assert_eq!(s.degraded_files, 1);
        assert_eq!(s.pending_bytes, 1);
        assert_eq!(p.index.as_ref().unwrap().degraded(&p).len(), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn add_and_drop_copies_update_the_index() {
        let mut idx = FileIndex::new();
        idx.add_copy("a.txt", "d1", 10, 100);
        idx.add_copy("a.txt", "d2", 10, 100);
        assert_eq!(idx.get("a.txt").unwrap().copies.len(), 2);
        // adding the same disk twice does not double-count
        idx.add_copy("a.txt", "d1", 10, 100);
        assert_eq!(idx.get("a.txt").unwrap().copies.len(), 2);
        idx.drop_copy("a.txt", "d1");
        assert_eq!(idx.get("a.txt").unwrap().copies.len(), 1);
        idx.drop_copy("a.txt", "d2");
        assert!(idx.get("a.txt").is_none(), "no copies left -> not indexed");
    }

    #[test]
    fn read_any_falls_through_to_a_working_copy() {
        let b = tmp("readany");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"from-d0");
        plant(&p, 1, "a.txt", b"from-d1");
        p.index = Some(FileIndex::scan(&p).unwrap());
        let data = read_any(&p, "a.txt").unwrap();
        assert!(data == b"from-d0" || data == b"from-d1");

        // Break the first copy on disk; the second still serves the read.
        let first = p.disks[0].id.clone();
        let second = p.disks[1].id.clone();
        {
            let idx = p.index.as_mut().unwrap();
            let e = idx.files.get_mut("a.txt").unwrap();
            e.copies = vec![first.clone(), second.clone()];
        }
        std::fs::remove_file(p.file_path(&p.disks[0], "a.txt")).unwrap();
        assert_eq!(read_any(&p, "a.txt").unwrap(), b"from-d1");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn read_any_without_an_index_says_so() {
        let b = tmp("noindex");
        let p = make_pool(&b, 1);
        let err = read_any(&p, "a.txt").unwrap_err();
        assert!(err.to_string().contains("index"), "{err}");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn old_index_versions_are_rebuilt() {
        let b = tmp("version");
        let mut p = make_pool(&b, 1);
        plant(&p, 0, "a.txt", b"x");
        let mut old = FileIndex::new();
        old.version = 99;
        p.index = Some(old);
        let fresh = FileIndex::ensure_current(&p).unwrap();
        assert_eq!(fresh.version, version());
        assert_eq!(fresh.len(), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn missing_disks_are_reported() {
        let b = tmp("missing");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"x");
        plant(&p, 1, "a.txt", b"x");
        p.index = Some(FileIndex::scan(&p).unwrap());
        assert!(p.index.as_ref().unwrap().missing_disks(&p).is_empty());
        std::fs::remove_dir_all(b.join("d1")).unwrap();
        let missing = p.index.as_ref().unwrap().missing_disks(&p);
        assert_eq!(missing.len(), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn store_persists_the_index() {
        let b = tmp("persist");
        let store = PoolStore::at(b.join("pools.json"));
        let mut p = make_pool(&b, 1);
        plant(&p, 0, "a.txt", b"x");
        p.index = Some(FileIndex::scan(&p).unwrap());
        store.save(&p).unwrap();
        let back = store.get(&p.id).unwrap();
        assert_eq!(back.index.unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn disk_helpers_do_not_panic_on_missing_paths() {
        let d = PoolDisk::new("d", "D", "/definitely/not/here");
        assert_eq!(d.free_space(), 0);
        assert_eq!(d.room_for_new_data(), 0);
        assert!(!d.usable());
    }
}
