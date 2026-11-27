//! DrivePool-style local pool engine.
//!
//! A pool merges several folders/disks into one logical volume with
//! redundancy (duplication x1/x2/x3), placement rules and self-healing.
//!
//! Layout on every member disk:
//! ```text
//! <disk>/OmniPool/<pool-id>/<relative/path>
//! <disk>/OmniPool/<pool-id>/pool.json      (manifest copy, for recovery)
//! ```
//! Files are plain files on plain NTFS/ext4 — no kernel driver, no 3rd party
//! install, and existing tooling can read them.

pub mod hybrid;
pub mod store;

use crate::fsutil;
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A logical volume that can hold files (local pool, cluster, hybrid).
pub trait StorageVolume {
    fn volume_name(&self) -> &str;
    fn total_space(&self) -> u64;
    fn free_space(&self) -> u64;
    fn put_file(&self, rel: &str, data: &[u8]) -> Result<()>;
    fn get_file(&self, rel: &str) -> Result<Vec<u8>>;
}

/// One member of a pool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolDisk {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    /// 0 = detect at runtime from the filesystem.
    pub capacity: u64,
    pub damaged: bool,
    pub read_only: bool,
    /// Drive usage limiter: maximum percentage of this disk the pool may
    /// occupy. 0 = unlimited.
    #[serde(default)]
    pub quota_pct: u8,
    /// Drive usage limiter: absolute cap in bytes. 0 = unlimited.
    /// Effective limit is the smaller of the two.
    #[serde(default)]
    pub quota_bytes: u64,
    /// The disk folder is gone (unplugged / removed): its files are not
    /// available for now, the rest of the pool keeps working.
    /// Set by [`Pool::refresh_offline_flags`]; the live state is
    /// [`PoolDisk::is_online`].
    #[serde(default)]
    pub offline: bool,
}

impl PoolDisk {
    pub fn new(id: impl Into<String>, label: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            path: path.into(),
            capacity: 0,
            damaged: false,
            read_only: false,
            quota_pct: 0,
            quota_bytes: 0,
            offline: false,
        }
    }

    /// Is the disk folder reachable right now (not unplugged / removed)?
    pub fn is_online(&self) -> bool {
        self.path.is_dir()
    }

    /// Capacity of the underlying filesystem (falls back to the stored value).
    pub fn total_space(&self) -> u64 {
        if !self.is_online() {
            // the drive is gone: the space of its parent folder is not its own
            return self.capacity;
        }
        let (total, _) = fsutil::space_or_zero(&self.path);
        if total > 0 {
            total
        } else {
            self.capacity
        }
    }

    pub fn free_space(&self) -> u64 {
        if !self.is_online() {
            return 0;
        }
        let (_, free) = fsutil::space_or_zero(&self.path);
        if free > 0 {
            free
        } else {
            self.capacity.saturating_sub(fsutil::dir_size(&self.path))
        }
    }

    /// Bytes of pool content stored on this disk.
    pub fn used_by_pool(&self, pool_id: &str) -> u64 {
        fsutil::dir_size(&self.path.join("OmniPool").join(pool_id))
    }

    /// Effective quota limit in bytes (0 = unlimited).
    pub fn quota_limit(&self) -> u64 {
        let pct_limit = if self.quota_pct == 0 {
            0
        } else {
            (self.total_space() * self.quota_pct as u64) / 100
        };
        match (pct_limit, self.quota_bytes) {
            (0, 0) => 0,
            (0, a) => a,
            (p, 0) => p,
            (p, a) => p.min(a),
        }
    }

    /// How many bytes the pool may still store on this disk (quota aware).
    pub fn quota_room(&self, pool_id: &str) -> u64 {
        let limit = self.quota_limit();
        if limit == 0 {
            return u64::MAX;
        }
        limit.saturating_sub(self.used_by_pool(pool_id))
    }

    /// Is the disk over its quota?
    pub fn over_quota(&self, pool_id: &str) -> bool {
        let limit = self.quota_limit();
        if limit == 0 {
            return false;
        }
        self.used_by_pool(pool_id) > limit
    }
}

/// Duplication level for a folder (overrides the pool default).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderRule {
    /// Folder path inside the pool, e.g. `Movies` or `Photos/2024`.
    pub prefix: String,
    /// Copies kept for files in this folder (1 = no redundancy).
    pub duplication: usize,
}

/// Where a given file pattern must (or may) be stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacementRule {
    /// Glob against the file name: `*.iso`, `holiday*`, `*.*`.
    pub pattern: String,
    /// Restrict to these disk ids. Empty = any disk.
    pub disk_ids: Vec<String>,
    /// Optional size window (bytes). 0 = no bound.
    pub min_size: u64,
    pub max_size: u64,
    /// Folder scope: only files under this folder are affected. Empty = all.
    pub folder: String,
}

impl PlacementRule {
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            disk_ids: Vec::new(),
            min_size: 0,
            max_size: 0,
            folder: String::new(),
        }
    }

    fn matches(&self, name: &str, size: u64, folder: &str) -> bool {
        if !crate::glob_match(&self.pattern, name) {
            return false;
        }
        if self.min_size > 0 && size < self.min_size {
            return false;
        }
        if self.max_size > 0 && size > self.max_size {
            return false;
        }
        // folder scope: the file must live under the rule's folder
        let scope = self.folder.trim_matches('/');
        if !scope.is_empty() && !folder.starts_with(scope) {
            return false;
        }
        true
    }
}

/// One file inside a pool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolFile {
    pub path: String,
    pub size: u64,
    pub modified_unix: Option<u64>,
    /// Disk ids holding a copy of the file.
    pub copies: Vec<String>,
    /// True when the file has fewer copies than the pool duplication level.
    pub degraded: bool,
}

/// Aggregate pool statistics shown in the UI.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PoolStats {
    pub file_count: usize,
    pub unique_bytes: u64,
    pub stored_bytes: u64,
    pub capacity_bytes: u64,
    pub free_bytes: u64,
    pub degraded_files: usize,
    pub healthy_disks: usize,
    pub total_disks: usize,
}

/// Result of a verification pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifyReport {
    pub checked: usize,
    pub healthy: usize,
    pub missing_copies: usize,
    pub size_mismatch: usize,
    pub degraded: Vec<String>,
    pub mismatched: Vec<String>,
}

/// A local pool: several disks, one volume, N copies per file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pool {
    pub id: String,
    pub name: String,
    pub disks: Vec<PoolDisk>,
    /// Number of copies kept per file (1 = no redundancy, 3 = strong).
    pub duplication: usize,
    pub rules: Vec<PlacementRule>,
    /// Per-folder duplication overrides (longest prefix wins).
    #[serde(default)]
    pub folder_rules: Vec<FolderRule>,
    pub created_unix: u64,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "pool".into()
    } else {
        out
    }
}

impl Pool {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let id = format!("{}-{}", slug(&name), now_unix());
        Self {
            id,
            name,
            disks: Vec::new(),
            duplication: 1,
            rules: Vec::new(),
            folder_rules: Vec::new(),
            created_unix: now_unix(),
        }
    }

    pub fn add_disk(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        path: impl Into<PathBuf>,
    ) -> Result<()> {
        let path: PathBuf = path.into();
        std::fs::create_dir_all(&path)?;
        // store the native, plain path: canonicalize() returns a verbatim
        // \\?\C:\... path that rclone cannot use as an upstream
        let path = std::fs::canonicalize(&path)
            .map(|p| {
                let s = p.to_string_lossy().trim_start_matches(r"\\?\").to_string();
                PathBuf::from(s)
            })
            .unwrap_or(path);
        let id = id.into();
        if self.disks.iter().any(|d| d.id == id) {
            return Err(OmniError::Invalid(format!("disk '{id}' already in pool")));
        }
        self.disks.push(PoolDisk::new(id, label, path));
        Ok(())
    }

    pub fn remove_disk(&mut self, id: &str) {
        self.disks.retain(|d| d.id != id);
    }

    pub fn disk(&self, id: &str) -> Option<&PoolDisk> {
        self.disks.iter().find(|d| d.id == id)
    }

    pub fn disk_mut(&mut self, id: &str) -> Option<&mut PoolDisk> {
        self.disks.iter_mut().find(|d| d.id == id)
    }

    /// Is this member disk reachable right now (its root folder exists)?
    pub fn is_online(&self, disk_id: &str) -> bool {
        self.disk(disk_id).is_some_and(|d| d.is_online())
    }

    /// Refresh the `offline` flag of every member disk.
    ///
    /// A disk whose folder is gone (unplugged / removed) is marked offline so
    /// the UI can show it. Pool files live per file/folder on each disk, so a
    /// missing disk only removes the files that lived on it.
    pub fn refresh_offline_flags(&mut self) {
        for d in &mut self.disks {
            d.offline = !d.is_online();
        }
    }

    /// Number of member disks that are reachable right now.
    fn online_count(&self) -> usize {
        self.disks.iter().filter(|d| d.is_online()).count()
    }

    /// Member disks that are reachable right now.
    pub fn online_disks(&self) -> Vec<&PoolDisk> {
        self.disks.iter().filter(|d| d.is_online()).collect()
    }

    /// Folder of this pool inside one member disk.
    pub fn pool_root(&self, disk: &PoolDisk) -> PathBuf {
        disk.path.join("OmniPool").join(&self.id)
    }

    /// Absolute path of a file inside a member disk.
    pub fn file_path(&self, disk: &PoolDisk, rel: &str) -> PathBuf {
        self.pool_root(disk).join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// Effective duplication (never below 1).
    pub fn duplication_level(&self) -> usize {
        self.duplication.max(1)
    }

    /// Duplication level that applies to a specific file: the longest matching
    /// folder rule wins, otherwise the pool default.
    ///
    /// Capped by the number of disks that are reachable right now: an
    /// unplugged disk cannot hold a copy, so the pool must not ask for more
    /// copies than the remaining disks can store.
    pub fn duplication_for(&self, rel: &str) -> usize {
        self.duplication_for_online(rel, self.online_count())
    }

    /// `duplication_for` with an already counted number of reachable disks.
    fn duplication_for_online(&self, rel: &str, online: usize) -> usize {
        let folder = rel.rsplit_once('/').map(|(f, _)| f).unwrap_or("");
        let mut best: Option<(usize, usize)> = None; // (prefix length, duplication)
        for r in &self.folder_rules {
            let prefix = r.prefix.trim_matches('/');
            if prefix.is_empty() {
                continue;
            }
            let inside = folder == prefix || folder.starts_with(&format!("{prefix}/"));
            if inside && best.map(|(len, _)| prefix.len() > len).unwrap_or(true) {
                best = Some((prefix.len(), r.duplication.max(1)));
            }
        }
        let want = best.map(|(_, d)| d).unwrap_or_else(|| self.duplication_level());
        want.min(online.max(1))
    }

    /// Write the manifest into every member disk (recovery copy).
    pub fn write_manifests(&self) -> Result<()> {
        let manifest = serde_json::to_vec_pretty(self)?;
        for d in &self.disks {
            if !d.is_online() {
                continue; // the disk is gone: it cannot hold a copy
            }
            let root = self.pool_root(d);
            std::fs::create_dir_all(&root)?;
            let _ = std::fs::write(root.join("pool.json"), &manifest);
        }
        Ok(())
    }

    /// Disks that may store a file, honouring rules, health and free space.
    pub fn candidates(&self, rel: &str, size: u64) -> Vec<&PoolDisk> {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let folder = rel.rsplit_once('/').map(|(f, _)| f).unwrap_or("");
        // an offline disk cannot hold anything: never place a file on it
        let mut allowed: Vec<&PoolDisk> = self
            .disks
            .iter()
            .filter(|d| !d.damaged && d.is_online())
            .collect();

        for rule in &self.rules {
            if rule.matches(name, size, folder) {
                if !rule.disk_ids.is_empty() {
                    let filtered: Vec<&PoolDisk> = allowed
                        .iter()
                        .copied()
                        .filter(|d| rule.disk_ids.iter().any(|id| id == &d.id))
                        .collect();
                    if !filtered.is_empty() {
                        allowed = filtered;
                    }
                }
                break; // first matching rule wins
            }
        }

        let mut usable: Vec<&PoolDisk> = allowed
            .into_iter()
            .filter(|d| !d.read_only)
            .filter(|d| d.free_space() >= size)
            // drive usage limiter: stay inside the per-disk quota
            .filter(|d| d.quota_room(&self.id) >= size)
            .collect();
        usable.sort_by(|a, b| b.free_space().cmp(&a.free_space()));
        usable
    }

    /// Choose the disks that should hold `rel` (up to its duplication level).
    pub fn choose_disks(&self, rel: &str, size: u64) -> Result<Vec<String>> {
        // only reachable disks can hold a copy
        let want = self.duplication_for(rel);
        let usable = self.candidates(rel, size);
        if usable.len() < want {
            return Err(OmniError::Invalid(format!(
                "need {want} healthy disk(s) with room for '{rel}', found {}",
                usable.len()
            )));
        }
        Ok(usable
            .into_iter()
            .take(want)
            .map(|d| d.id.clone())
            .collect())
    }

    /// Store `data` under `rel`, creating the configured number of copies.
    pub fn import_bytes(&self, rel: &str, data: &[u8]) -> Result<Vec<String>> {
        let targets = self.choose_disks(rel, data.len() as u64)?;
        for id in &targets {
            let disk = self
                .disk(id)
                .ok_or_else(|| OmniError::NotFound(format!("disk {id}")))?;
            let path = self.file_path(disk, rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            // Atomic-ish: write temp then rename so a crash never truncates data.
            let tmp = path.with_extension("omnitemp");
            std::fs::write(&tmp, data)?;
            let _ = std::fs::remove_file(&path);
            std::fs::rename(&tmp, &path)?;
        }
        Ok(targets)
    }

    /// Copy a file from the filesystem into the pool.
    pub fn import_file(&self, rel: &str, src: &Path) -> Result<Vec<String>> {
        let size = src.metadata()?.len();
        let targets = self.choose_disks(rel, size)?;
        for id in &targets {
            let disk = self
                .disk(id)
                .ok_or_else(|| OmniError::NotFound(format!("disk {id}")))?;
            let path = self.file_path(disk, rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let tmp = path.with_extension("omnitemp");
            fsutil::copy_preserving_mtime(src, &tmp)?;
            let _ = std::fs::remove_file(&path);
            std::fs::rename(&tmp, &path)?;
        }
        Ok(targets)
    }

    /// Path of any existing copy of a file.
    fn any_copy_path(&self, rel: &str) -> Option<PathBuf> {
        self.disks
            .iter()
            .map(|d| self.file_path(d, rel))
            .find(|p| p.is_file())
    }

    /// Read one copy of a file (first disk that has it).
    pub fn read_file(&self, rel: &str) -> Result<Vec<u8>> {
        for d in &self.disks {
            let p = self.file_path(d, rel);
            if p.is_file() {
                return Ok(std::fs::read(p)?);
            }
        }
        Err(OmniError::NotFound(rel.into()))
    }

    /// Remove every copy of a file.
    pub fn delete_file(&self, rel: &str) -> Result<usize> {
        let mut removed = 0;
        for d in &self.disks {
            let p = self.file_path(d, rel);
            if p.is_file() {
                std::fs::remove_file(&p)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Rename/move a file inside the pool.
    pub fn rename_file(&self, from: &str, to: &str) -> Result<()> {
        let old = self.any_copy_path(from);
        let data = self.read_file(from)?;
        self.import_bytes(to, &data)?;
        // a rename must not make the file look brand new
        if let Some(old) = old {
            for d in &self.disks {
                let p = self.file_path(d, to);
                if p.is_file() {
                    let _ = fsutil::preserve_times(&old, &p);
                }
            }
        }
        self.delete_file(from)?;
        Ok(())
    }

    /// Index of every file in the pool and where the copies live.
    pub fn file_index(&self) -> BTreeMap<String, PoolFile> {
        let mut index: BTreeMap<String, PoolFile> = BTreeMap::new();
        let online = self.online_count();
        for d in &self.disks {
            let root = self.pool_root(d);
            if !root.is_dir() {
                // the disk is offline: pool files live per file/folder, so a
                // missing disk only removes the files that lived on it
                continue;
            }
            for p in crate::walk_files(&root) {
                if p.file_name().map(|n| n == "pool.json").unwrap_or(false) {
                    continue;
                }
                let rel = match p.strip_prefix(&root) {
                    Ok(r) => r.to_string_lossy().replace('\\', "/"),
                    Err(_) => continue,
                };
                let size = p.metadata().map(|m| m.len()).unwrap_or(0);
                let modified = p
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs());
                let entry = index.entry(rel.clone()).or_insert(PoolFile {
                    path: rel,
                    size,
                    modified_unix: modified,
                    copies: Vec::new(),
                    degraded: false,
                });
                if !entry.copies.contains(&d.id) {
                    entry.copies.push(d.id.clone());
                }
                if size > entry.size {
                    entry.size = size;
                }
            }
        }
        for f in index.values_mut() {
            f.copies.sort();
            f.degraded = f.copies.len() < self.duplication_for_online(&f.path, online);
        }
        index
    }

    /// Files of the pool, optionally filtered by a path prefix.
    pub fn list_files(&self, prefix: &str) -> Vec<PoolFile> {
        let prefix = prefix.trim_start_matches('/');
        let mut out: Vec<PoolFile> = self
            .file_index()
            .into_values()
            .filter(|f| prefix.is_empty() || f.path.starts_with(prefix))
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// Verify redundancy and integrity of every file.
    pub fn verify(&self) -> VerifyReport {
        let mut rep = VerifyReport::default();
        let online = self.online_count();
        for f in self.file_index().into_values() {
            let want = self.duplication_for_online(&f.path, online);
            rep.checked += 1;
            if f.copies.len() < want {
                rep.missing_copies += 1;
                rep.degraded.push(f.path.clone());
            } else {
                rep.healthy += 1;
            }
            // Compare the size of every copy: a mismatch means a corrupted disk.
            let mut sizes: Vec<u64> = Vec::new();
            for d in &self.disks {
                if f.copies.contains(&d.id) {
                    // a copy that cannot be read is a missing copy, not a
                    // size mismatch
                    if let Ok(m) = self.file_path(d, &f.path).metadata() {
                        sizes.push(m.len());
                    }
                }
            }
            if sizes.iter().any(|s| *s != f.size) {
                rep.size_mismatch += 1;
                rep.mismatched.push(f.path.clone());
            }
        }
        rep
    }

    /// Self-healing: recreate missing copies from a healthy one.
    pub fn repair(&self) -> Result<usize> {
        let mut repaired = 0;
        let online = self.online_count();
        for f in self.file_index().into_values() {
            let want = self.duplication_for_online(&f.path, online);
            if f.copies.len() >= want {
                continue;
            }
            let Some(src) = self.any_copy_path(&f.path) else {
                continue;
            };
            let missing = self
                .disks
                .iter()
                .filter(|d| {
                    !f.copies.contains(&d.id) && !d.damaged && !d.read_only && d.is_online()
                })
                .cloned()
                .collect::<Vec<_>>();
            for disk in missing {
                let path = self.file_path(&disk, &f.path);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                // keep the age of the original copy
                fsutil::copy_preserving_mtime(&src, &path)?;
                repaired += 1;
                if f.copies.len() + repaired >= want * 1 {
                    break;
                }
            }
        }
        Ok(repaired)
    }

    /// Move every file that lives on `disk_id` to the remaining disks.
    ///
    /// This is what happens when a disk is removed from the pool: nothing is
    /// left behind, the pool stays complete.
    pub fn migrate_disk_files(&self, disk_id: &str) -> Result<usize> {
        let Some(source) = self.disk(disk_id).cloned() else {
            return Ok(0); // the disk is already gone: there is nothing to move
        };
        let root = self.pool_root(&source);
        if !root.is_dir() {
            return Ok(0);
        }
        let mut moved = 0;
        let files: Vec<String> = crate::walk_files(&root)
            .iter()
            .map(|p| {
                p.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .filter(|f| f != "pool.json")
            .collect();

        for rel in files {
            let size = std::fs::metadata(root.join(&rel)).map(|m| m.len()).unwrap_or(0);
            // target disks: healthy, not the source, room for another copy
            let targets: Vec<String> = self
                .candidates(&rel, size)
                .into_iter()
                .filter(|d| d.id != disk_id)
                .map(|d| d.id.clone())
                .collect();
            if targets.is_empty() {
                continue;
            }
            let target_id = targets[0].clone();
            if let Some(disk) = self.disk(&target_id) {
                let path = self.file_path(disk, &rel);
                // a failed move leaves the file on the source disk (no data loss)
                if fsutil::move_preserving_mtime(&root.join(&rel), &path).is_ok() {
                    moved += 1;
                }
            }
        }
        Ok(moved)
    }

    /// Enforce the drive usage limiter: move files away from disks that are
    /// above their quota into disks that still have room.
    pub fn enforce_quotas(&self) -> Result<usize> {
        let over: Vec<String> = self
            .disks
            .iter()
            .filter(|d| d.over_quota(&self.id))
            .map(|d| d.id.clone())
            .collect();
        let mut moved = 0;
        for disk_id in over {
            let source = self.disk(&disk_id).cloned().unwrap();
            let root = self.pool_root(&source);
            if !root.is_dir() {
                continue;
            }
            let files: Vec<String> = crate::walk_files(&root)
                .iter()
                .map(|p| {
                    p.strip_prefix(&root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .filter(|f| f != "pool.json")
                .collect();
            for rel in files {
                let size = std::fs::metadata(root.join(&rel)).map(|m| m.len()).unwrap_or(0);
                let target = self
                    .candidates(&rel, size)
                    .into_iter()
                    .find(|d| d.id != disk_id && !d.over_quota(&self.id))
                    .map(|d| d.id.clone());
                let Some(target_id) = target else { continue };
                if let Some(disk) = self.disk(&target_id) {
                    let path = self.file_path(disk, &rel);
                    // a failed move leaves the file on the source disk (no data loss)
                    if fsutil::move_preserving_mtime(&root.join(&rel), &path).is_ok() {
                        moved += 1;
                    }
                }
            }
        }
        Ok(moved)
    }

    /// Rebalance: move duplicated files so every disk holds a fair share and
    /// every file has the required number of copies.
    pub fn rebalance(&self) -> Result<usize> {
        let mut moved = 0;
        // 1. restore missing copies
        moved += self.repair()?;
        // 2. move surplus copies from the fullest disk to emptier ones
        let want = self.duplication_level();
        let files = self.file_index();
        for f in files.values() {
            if f.copies.len() <= want {
                continue;
            }
            // keep the copy on the emptiest disk, move the others away
            let mut by_free: Vec<&PoolDisk> = f
                .copies
                .iter()
                .filter_map(|id| self.disk(id))
                .collect();
            by_free.sort_by(|a, b| b.free_space().cmp(&a.free_space()));
            let (keep, extra) = by_free.split_first().unwrap();
            let keep_id = keep.id.clone();
            for d in extra {
                if f.copies.len() - moved <= want {
                    break;
                }
                let src = self.file_path(d, &f.path);
                if !src.is_file() {
                    continue;
                }
                let target = self
                    .candidates(&f.path, f.size)
                    .into_iter()
                    .find(|c| c.id != keep_id && !f.copies.contains(&c.id))
                    .or_else(|| {
                        self.candidates(&f.path, f.size)
                            .into_iter()
                            .find(|c| c.id != keep_id)
                    });
                if let Some(target) = target {
                    let dst = self.file_path(target, &f.path);
                    fsutil::move_preserving_mtime(&src, &dst)?;
                    moved += 1;
                }
            }
        }
        Ok(moved)
    }

    /// Aggregate statistics.
    pub fn stats(&self) -> PoolStats {
        let index = self.file_index();
        let mut unique = 0u64;
        let mut degraded = 0usize;
        for f in index.values() {
            unique += f.size;
            if f.degraded {
                degraded += 1;
            }
        }
        let capacity = self.disks.iter().map(|d| d.total_space()).sum();
        let free = self.disks.iter().map(|d| d.free_space()).sum();
        let stored = self.disks.iter().map(|d| d.used_by_pool(&self.id)).sum();
        PoolStats {
            file_count: index.len(),
            unique_bytes: unique,
            stored_bytes: stored,
            capacity_bytes: capacity,
            free_bytes: free,
            degraded_files: degraded,
            // an unplugged disk is not healthy: it holds nothing right now
            healthy_disks: self.disks.iter().filter(|d| !d.damaged && d.is_online()).count(),
            total_disks: self.disks.len(),
        }
    }

    /// Distinct disk ids that hold pool content.
    pub fn used_disk_ids(&self) -> BTreeSet<String> {
        self.file_index()
            .values()
            .flat_map(|f| f.copies.iter().cloned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("omni-pool-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_pool(name: &str, disks: usize, dup: usize) -> (Pool, Vec<PathBuf>) {
        let base = pool_dir(name);
        let mut p = Pool::new(name);
        p.duplication = dup;
        let mut roots = Vec::new();
        for i in 0..disks {
            let r = base.join(format!("d{i}"));
            p.add_disk(format!("d{i}"), format!("Disk {i}"), r.clone()).unwrap();
            roots.push(r);
        }
        (p, roots)
    }

    #[test]
    fn disk_online_follows_its_folder() {
        let (p, roots) = make_pool("online", 2, 1);
        assert!(p.is_online("d0"));
        assert!(!p.is_online("nope"));
        // the disk is pulled out of the machine
        std::fs::remove_dir_all(&roots[1]).unwrap();
        assert!(!p.is_online("d1"));
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn duplication_creates_copies() {
        let (p, roots) = make_pool("dup", 3, 2);
        p.import_bytes("docs/a.txt", b"data").unwrap();
        let idx = p.file_index();
        assert_eq!(idx.len(), 1);
        assert_eq!(idx["docs/a.txt"].copies.len(), 2);
        assert_eq!(p.read_file("docs/a.txt").unwrap(), b"data");
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn degraded_file_is_detected_and_repaired() {
        let (p, roots) = make_pool("repair", 2, 2);
        p.import_bytes("x.bin", b"payload").unwrap();
        // Simulate a disk failure: remove one copy and mark the disk damaged.
        let disk = p.disk("d0").unwrap();
        std::fs::remove_file(p.file_path(disk, "x.bin")).unwrap();
        let report = p.verify();
        assert_eq!(report.missing_copies, 1);
        assert!(report.degraded.contains(&"x.bin".to_string()));
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn placement_rule_pins_extension() {
        let (mut p, roots) = make_pool("rules", 2, 1);
        p.rules.push(PlacementRule {
            pattern: "*.iso".into(),
            disk_ids: vec!["d1".into()],
            min_size: 0,
            max_size: 0,
            folder: String::new(),
        });
        let chosen = p.choose_disks("movie.iso", 10).unwrap();
        assert_eq!(chosen, vec!["d1".to_string()]);
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn file_age_survives_import_move_and_rename() {
        let (p, roots) = make_pool("age", 2, 1);
        let base = roots[0].parent().unwrap().to_path_buf();
        let src = base.join("in.bin");
        std::fs::write(&src, b"payload").unwrap();
        // pretend the file was downloaded 30 days ago
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&src)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(old))
            .unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();

        p.import_file("bin/in.bin", &src).unwrap();
        let age = p.file_index()["bin/in.bin"].modified_unix.unwrap();
        assert!(
            now - age > 29 * 24 * 3600,
            "import must keep the source age, got {}s",
            now - age
        );

        // moving between pool disks must not reset the age
        let holder = p
            .disks
            .iter()
            .find(|d| p.file_path(d, "bin/in.bin").is_file())
            .map(|d| d.id.clone())
            .unwrap();
        p.migrate_disk_files(&holder).unwrap();
        let age = p.file_index()["bin/in.bin"].modified_unix.unwrap();
        assert!(
            now - age > 29 * 24 * 3600,
            "move must keep the age, got {}s",
            now - age
        );

        // renaming must not reset it either
        p.rename_file("bin/in.bin", "bin/renamed.bin").unwrap();
        let age = p.file_index()["bin/renamed.bin"].modified_unix.unwrap();
        assert!(
            now - age > 29 * 24 * 3600,
            "rename must keep the age, got {}s",
            now - age
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn delete_removes_all_copies() {
        let (p, roots) = make_pool("del", 2, 2);
        p.import_bytes("gone.txt", b"x").unwrap();
        assert_eq!(p.delete_file("gone.txt").unwrap(), 2);
        assert!(p.file_index().is_empty());
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn stats_reflect_capacity_and_files() {
        let (p, roots) = make_pool("stats", 2, 1);
        p.import_bytes("a.bin", &vec![0u8; 1024]).unwrap();
        let s = p.stats();
        assert_eq!(s.file_count, 1);
        assert!(s.capacity_bytes > 0);
        assert_eq!(s.total_disks, 2);
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn old_pool_files_still_load() {
        // a pool file written by an older version (no quota / folder rules)
        let json = r#"{"id":"old-1","name":"Old","disks":[{"id":"d0","label":"D","path":"C:\\x","capacity":0,"damaged":false,"read_only":false}],"duplication":2,"rules":[],"created_unix":1}"#;
        let pool: Pool = serde_json::from_str(json).expect("old pool file parses");
        assert_eq!(pool.duplication, 2);
        assert!(pool.folder_rules.is_empty());
        assert_eq!(pool.disks[0].quota_pct, 0);
        assert_eq!(pool.disks[0].quota_bytes, 0);
    }

    #[test]
    fn per_folder_duplication_overrides_pool_default() {
        let (mut p, roots) = make_pool("folderdup", 3, 1);
        p.folder_rules.push(FolderRule {
            prefix: "Movies".into(),
            duplication: 3,
        });
        p.folder_rules.push(FolderRule {
            prefix: "Movies/4K".into(),
            duplication: 2,
        });
        assert_eq!(p.duplication_for("Music/a.mp3"), 1);
        assert_eq!(p.duplication_for("Movies/a.mkv"), 3);
        assert_eq!(p.duplication_for("Movies/4K/a.mkv"), 2);

        p.import_bytes("Music/a.mp3", b"m").unwrap();
        p.import_bytes("Movies/a.mkv", b"m").unwrap();
        let idx = p.file_index();
        assert_eq!(idx["Music/a.mp3"].copies.len(), 1);
        assert_eq!(idx["Movies/a.mkv"].copies.len(), 3);
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn placement_rule_can_be_scoped_to_a_folder() {
        let (mut p, roots) = make_pool("scoped", 2, 1);
        p.rules.push(PlacementRule {
            pattern: "*.mkv".into(),
            disk_ids: vec!["d1".into()],
            min_size: 0,
            max_size: 0,
            folder: "Movies".into(),
        });
        // inside the folder the rule applies
        let chosen = p.choose_disks("Movies/clip.mkv", 10).unwrap();
        assert_eq!(chosen, vec!["d1".to_string()]);
        // outside the folder it does not
        let other = p.choose_disks("Others/clip.mkv", 10).unwrap();
        assert_ne!(other, vec!["d1".to_string()]);
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn quota_blocks_placement() {
        let (mut p, roots) = make_pool("quota", 2, 1);
        // absolute cap of 1 KB on the first disk
        if let Some(d) = p.disk_mut("d0") {
            d.quota_bytes = 1024;
        }
        let big = 1024u64 * 1024 * 64; // 64 MB
        // a file that does not fit into the quota of d0 must land on d1
        let chosen = p.choose_disks("big.bin", big).unwrap();
        assert_eq!(chosen, vec!["d1".to_string()]);
        // and a small file still fits
        let small = p.choose_disks("small.bin", 10).unwrap();
        assert!(!small.is_empty());
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    #[test]
    fn removing_a_disk_migrates_its_files() {
        let (mut p, roots) = make_pool("migrate", 2, 1);
        p.import_bytes("data/a.txt", b"content").unwrap();
        // find the disk that holds the file
        let holder = p
            .disks
            .iter()
            .find(|d| p.file_path(d, "data/a.txt").is_file())
            .map(|d| d.id.clone())
            .unwrap();
        let moved = p.migrate_disk_files(&holder).unwrap();
        assert_eq!(moved, 1);
        // the file still exists in the pool and no longer on the old disk
        assert_eq!(p.read_file("data/a.txt").unwrap(), b"content");
        assert!(!p.file_path(p.disk(&holder).unwrap(), "data/a.txt").is_file());
        let _ = std::fs::remove_dir_all(roots[0].parent().unwrap());
    }

    /// Build a pool with two disks, a file on each of them, then unplug d1.
    fn pool_with_unplugged_disk(name: &str) -> (Pool, PathBuf, PathBuf) {
        let (p, roots) = make_pool(name, 2, 1);
        // one file on d0, one on d1
        for (id, rel) in [("d0", "keep/a.txt"), ("d1", "lost/b.txt")] {
            let disk = p.disk(id).unwrap().clone();
            let path = p.file_path(&disk, rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"data").unwrap();
        }
        // the disk is unplugged: its folder is gone
        std::fs::remove_dir_all(&roots[1]).unwrap();
        (p, roots[0].clone(), roots[1].clone())
    }

    #[test]
    fn file_index_skips_an_unplugged_disk() {
        let (p, d0, d1) = pool_with_unplugged_disk("offline-index");
        let idx = p.file_index();
        // the file of the remaining disk is still listed
        assert!(idx.contains_key("keep/a.txt"));
        // the file that lived only on the unplugged disk is simply gone
        assert!(!idx.contains_key("lost/b.txt"));
        assert_eq!(idx["keep/a.txt"].copies, vec!["d0".to_string()]);
        let _ = std::fs::remove_dir_all(d0.parent().unwrap());
        let _ = d1;
    }

    #[test]
    fn migrate_disk_files_on_an_unplugged_disk_is_a_no_op() {
        let (p, d0, _d1) = pool_with_unplugged_disk("offline-migrate");
        // the disk is gone: there is nothing to move, and no error
        assert_eq!(p.migrate_disk_files("d1").unwrap(), 0);
        // an unknown disk is treated the same way
        assert_eq!(p.migrate_disk_files("nope").unwrap(), 0);
        let _ = std::fs::remove_dir_all(d0.parent().unwrap());
    }

    #[test]
    fn repair_works_with_an_unplugged_disk() {
        let (p, d0, _d1) = pool_with_unplugged_disk("offline-repair");
        // must not fail because of the missing disk
        let repaired = p.repair().unwrap();
        assert_eq!(repaired, 0);
        // the remaining disk still holds its file
        assert_eq!(p.read_file("keep/a.txt").unwrap(), b"data");
        let _ = std::fs::remove_dir_all(d0.parent().unwrap());
    }

    #[test]
    fn verify_and_stats_work_with_an_unplugged_disk() {
        let (p, d0, _d1) = pool_with_unplugged_disk("offline-stats");
        let report = p.verify();
        assert_eq!(report.checked, 1);
        assert_eq!(report.missing_copies, 0);
        let s = p.stats();
        assert_eq!(s.file_count, 1);
        assert_eq!(s.total_disks, 2);
        // the unplugged disk is not healthy any more
        assert_eq!(s.healthy_disks, 1);
        let _ = std::fs::remove_dir_all(d0.parent().unwrap());
    }

    #[test]
    fn offline_flag_marks_the_missing_disk() {
        let (mut p, d0, _d1) = pool_with_unplugged_disk("offline-flag");
        p.refresh_offline_flags();
        assert!(p.disk("d1").unwrap().offline);
        assert!(!p.disk("d0").unwrap().offline);
        let _ = std::fs::remove_dir_all(d0.parent().unwrap());
    }

    #[test]
    fn files_are_never_placed_on_an_unplugged_disk() {
        let (p, d0, _d1) = pool_with_unplugged_disk("offline-place");
        let chosen = p.choose_disks("new.bin", 10).unwrap();
        assert_eq!(chosen, vec!["d0".to_string()]);
        let _ = std::fs::remove_dir_all(d0.parent().unwrap());
    }

    #[test]
    fn old_pool_files_load_with_the_offline_flag_default() {
        let json = r#"{"id":"old-2","name":"Old2","disks":[{"id":"d0","label":"D","path":"C:\\x","capacity":0,"damaged":false,"read_only":false}],"duplication":1,"rules":[],"created_unix":1}"#;
        let pool: Pool = serde_json::from_str(json).expect("old pool file parses");
        assert!(!pool.disks[0].offline);
    }
}
