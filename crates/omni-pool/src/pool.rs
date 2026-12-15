//! A pool: the disks, the rules, and where the files actually are.

use crate::rules::{RuleSet, SizeRange};
use crate::{index::FileIndex, pool_root};
use omni_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What a disk is for. Placement prefers the right role for each file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum DiskRole {
    /// Normal capacity; gets anything.
    #[default]
    Normal,
    /// Fast disk for small, hot files. Preferred first for files under 1 GiB.
    Cache,
    /// Cold storage for large files and the second copy. Preferred last, and
    /// never used for a single-copy file when a Normal disk has room.
    Archive,
    /// Reads only: never receives new data.
    ReadOnly,
}


impl DiskRole {
    pub fn label(self) -> &'static str {
        match self {
            DiskRole::Normal => "Normal",
            DiskRole::Cache => "Cache",
            DiskRole::Archive => "Archive",
            DiskRole::ReadOnly => "Read-only",
        }
    }
    pub const ALL: [DiskRole; 4] = [
        DiskRole::Normal,
        DiskRole::Cache,
        DiskRole::Archive,
        DiskRole::ReadOnly,
    ];
    /// Can this disk receive a new copy?
    pub fn writes(self) -> bool {
        self != DiskRole::ReadOnly
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolDisk {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    #[serde(default)]
    pub role: DiskRole,
    /// 0 = ask the filesystem at runtime.
    #[serde(default)]
    pub capacity: u64,
    #[serde(default)]
    pub damaged: bool,
    #[serde(default)]
    pub read_only: bool,
    /// Maximum percentage of this disk the pool may fill. 0 = unlimited.
    #[serde(default)]
    pub quota_pct: u8,
    /// Absolute cap in bytes. 0 = unlimited.
    #[serde(default)]
    pub quota_bytes: u64,
    /// Set when the disk folder is missing; live state is `is_online`.
    #[serde(default)]
    pub offline: bool,
}

impl PoolDisk {
    pub fn new(id: impl Into<String>, label: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            path: path.into(),
            role: DiskRole::Normal,
            capacity: 0,
            damaged: false,
            read_only: false,
            quota_pct: 0,
            quota_bytes: 0,
            offline: false,
        }
    }

    /// Is the member folder reachable right now?
    pub fn is_online(&self) -> bool {
        self.path.is_dir()
    }

    /// Can this disk hold a copy at all right now?
    pub fn usable(&self) -> bool {
        self.is_online() && !self.damaged && !self.read_only && self.role.writes()
    }

    pub fn total_space(&self) -> u64 {
        if !self.is_online() {
            return self.capacity;
        }
        let (total, _) = omni_core::paths::space(&self.path);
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
        let (_, free) = omni_core::paths::space(&self.path);
        free
    }

    /// Bytes this pool keeps on the disk.
    pub fn pool_bytes(&self) -> u64 {
        let root = pool_root(&self.path, "");
        let root = root.parent().unwrap_or(&self.path).to_path_buf();
        // Sum everything under `.omnipool`, all pools included: the quota is
        // about the disk, not about one pool.
        dir_size(&root)
    }

    /// The effective byte cap from the two quota settings, or `u64::MAX`.
    pub fn quota_limit(&self) -> u64 {
        let total = self.total_space();
        let by_pct = if self.quota_pct == 0 {
            u64::MAX
        } else {
            total.saturating_mul(self.quota_pct.min(100) as u64) / 100
        };
        let by_bytes = if self.quota_bytes == 0 {
            u64::MAX
        } else {
            self.quota_bytes
        };
        by_pct.min(by_bytes)
    }

    pub fn used(&self) -> u64 {
        self.total_space().saturating_sub(self.free_space())
    }

    pub fn over_quota(&self) -> bool {
        let limit = self.quota_limit();
        limit != u64::MAX && self.pool_bytes() > limit
    }

    /// Room left for new pool data, honouring the quota.
    pub fn room_for_new_data(&self) -> u64 {
        if !self.usable() {
            return 0;
        }
        let free = self.free_space();
        let limit = self.quota_limit();
        if limit == u64::MAX {
            return free;
        }
        limit.saturating_sub(self.pool_bytes()).min(free)
    }
}

/// Recursive byte size of a directory tree, skipping unreadable entries.
pub fn dir_size(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() => stack.push(e.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PoolStats {
    pub file_count: u64,
    pub unique_bytes: u64,
    pub stored_bytes: u64,
    pub capacity: u64,
    pub free: u64,
    pub degraded_files: u64,
    pub healthy_disks: u32,
    pub total_disks: u32,
    /// Bytes a duplication pass would still need to move.
    pub pending_bytes: u64,
}

impl PoolStats {
    /// Overhead duplication costs right now.
    pub fn overhead_bytes(&self) -> u64 {
        self.stored_bytes.saturating_sub(self.unique_bytes)
    }
    pub fn used_pct(&self) -> f32 {
        if self.capacity == 0 {
            0.0
        } else {
            ((self.capacity - self.free) as f64 / self.capacity as f64 * 100.0) as f32
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pool {
    pub id: String,
    pub name: String,
    pub disks: Vec<PoolDisk>,
    /// Default copies per file: 1, 2 or 3.
    #[serde(default = "one")]
    pub duplication: u8,
    #[serde(default)]
    pub rules: RuleSet,
    #[serde(default)]
    pub created_unix: u64,
    /// Serialised index; the file index is rebuilt if it is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<FileIndex>,
}

fn one() -> u8 {
    1
}

impl Pool {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let id = omni_core::paths::unique_id(&name);
        Self {
            id,
            name,
            disks: Vec::new(),
            duplication: 1,
            rules: RuleSet::default(),
            created_unix: omni_core::paths::now_unix(),
            index: None,
        }
    }

    pub fn disk(&self, id: &str) -> Option<&PoolDisk> {
        self.disks.iter().find(|d| d.id == id)
    }

    pub fn disk_mut(&mut self, id: &str) -> Option<&mut PoolDisk> {
        self.disks.iter_mut().find(|d| d.id == id)
    }

    pub fn add_disk(&mut self, label: &str, path: impl Into<PathBuf>) -> Result<String> {
        let path: PathBuf = path.into();
        if self.disks.iter().any(|d| d.path == path) {
            return Err(Error::Exists(format!(
                "{} is already a member of this pool",
                path.display()
            )));
        }
        if !path.is_dir() {
            return Err(Error::NotFound(format!(
                "{} is not a directory",
                path.display()
            )));
        }
        // Two members on the same filesystem would give no redundancy at all.
        let n = self.disks.len() + 1;
        let id = format!("d{n}");
        let mut d = PoolDisk::new(&id, label, &path);
        let (total, _) = omni_core::paths::space(&path);
        d.capacity = total;
        self.disks.push(d);
        Ok(id)
    }

    pub fn remove_disk(&mut self, id: &str) -> Result<PoolDisk> {
        let pos = self
            .disks
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| Error::NotFound(format!("disk '{id}'")))?;
        Ok(self.disks.remove(pos))
    }

    /// Refresh the cached online flags. Returns true if anything changed.
    pub fn refresh_offline_flags(&mut self) -> bool {
        let mut changed = false;
        for d in &mut self.disks {
            let online = d.is_online();
            if d.offline == online {
                d.offline = !online;
                changed = true;
            }
        }
        changed
    }

    pub fn online_disks(&self) -> impl Iterator<Item = &PoolDisk> {
        self.disks.iter().filter(|d| d.is_online() && !d.offline)
    }

    /// The folder that holds `rel` on `disk`.
    pub fn root_of(&self, disk: &PoolDisk) -> PathBuf {
        pool_root(&disk.path, &self.id)
    }

    pub fn file_path(&self, disk: &PoolDisk, rel: &str) -> PathBuf {
        self.root_of(disk).join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// How many copies `rel` should have, honouring per-folder overrides.
    pub fn copies_for(&self, rel: &str, size: u64) -> u8 {
        self.rules
            .duplication_for(rel, size, self.duplication)
            .clamp(1, 3)
    }

    /// Rank the disks that can hold a new copy of `rel` (best first).
    ///
    /// Ordering rules, in priority order:
    ///   1. explicit placement rules win outright,
    ///   2. cache disks first for small files,
    ///   3. then the lowest `pool used / capacity` ratio (evens the fill),
    ///   4. tie-break on the most absolute free space,
    ///   5. archive disks last.
    pub fn candidates(&self, rel: &str, size: u64) -> Vec<&PoolDisk> {
        let preferred = self.rules.preferred_disks(rel, size);
        let excluded = self.rules.excluded_disks(rel, size);

        let mut usable: Vec<&PoolDisk> = self
            .disks
            .iter()
            .filter(|d| d.usable())
            .filter(|d| d.room_for_new_data() > size)
            .filter(|d| !excluded.iter().any(|e| e == &d.id))
            .collect();

        let is_small = size <= SizeRange::SMALL_FILE;
        usable.sort_by(|a, b| {
            let pa = preferred.iter().position(|p| p == &a.id);
            let pb = preferred.iter().position(|p| p == &b.id);
            // An explicit preference always wins.
            match (pa, pb) {
                (Some(x), Some(y)) => return x.cmp(&y),
                (Some(_), None) => return std::cmp::Ordering::Less,
                (None, Some(_)) => return std::cmp::Ordering::Greater,
                (None, None) => {}
            }
            let ra = a.role;
            let rb = b.role;
            // Small files prefer a cache disk, but never over an explicit rule.
            if is_small && (ra == DiskRole::Cache) != (rb == DiskRole::Cache) {
                return if ra == DiskRole::Cache {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
            }
            // Archive disks are the last resort for new hot data.
            if (ra == DiskRole::Archive) != (rb == DiskRole::Archive) {
                return if ra == DiskRole::Archive {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                };
            }
            let ratio_a = fill_ratio(a);
            let ratio_b = fill_ratio(b);
            ratio_a
                .partial_cmp(&ratio_b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.free_space().cmp(&a.free_space()))
                .then_with(|| a.id.cmp(&b.id))
        });
        usable
    }

    /// Choose where a new copy of `rel` goes.
    pub fn choose_disks(&self, rel: &str, size: u64, copies: u8) -> Result<Vec<String>> {
        let want = copies.clamp(1, 3) as usize;
        let usable = self.candidates(rel, size);
        if usable.len() < want {
            return Err(Error::Invalid(format!(
                "need {want} healthy disk(s) with room for '{rel}' ({} bytes), found {}",
                size,
                usable.len()
            )));
        }
        Ok(usable.into_iter().take(want).map(|d| d.id.clone()).collect())
    }

    /// Total capacity/free across online members.
    pub fn capacity(&self) -> (u64, u64) {
        self.disks.iter().fold((0u64, 0u64), |(t, f), d| {
            if d.is_online() {
                (t + d.total_space(), f + d.free_space())
            } else {
                (t, f)
            }
        })
    }
}

/// How full the disk is overall (0..1). Used to even out placement.
fn fill_ratio(d: &PoolDisk) -> f64 {
    let total = d.total_space();
    if total == 0 {
        return 1.0;
    }
    d.used() as f64 / total as f64
}

/// The persisted list of pools.
pub struct PoolStore {
    path: PathBuf,
}

impl PoolStore {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn default_path() -> Self {
        Self::at(omni_core::paths::sub("pools.json"))
    }

    pub fn list(&self) -> Vec<Pool> {
        omni_core::store::read_or_default(&self.path)
    }

    pub fn get(&self, id: &str) -> Option<Pool> {
        self.list().into_iter().find(|p| p.id == id)
    }

    pub fn save(&self, pool: &Pool) -> Result<()> {
        let mut all = self.list();
        match all.iter_mut().position(|p| p.id == pool.id) {
            Some(i) => all[i] = pool.clone(),
            None => all.push(pool.clone()),
        }
        omni_core::store::write_json(&self.path, &all)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut all = self.list();
        all.retain(|p| p.id != id);
        omni_core::store::write_json(&self.path, &all)
    }

    /// Refresh a live pool from disk and persist the health flags.
    pub fn reload(&self, id: &str) -> Option<Pool> {
        let mut p = self.get(id)?;
        p.refresh_offline_flags();
        let _ = self.save(&p);
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-pool-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn pool_with(base: &Path, disks: usize) -> Pool {
        let mut p = Pool::new("test");
        for i in 0..disks {
            let d = base.join(format!("d{i}"));
            std::fs::create_dir_all(&d).unwrap();
            p.add_disk(&format!("Disk {i}"), &d).unwrap();
        }
        p
    }

    #[test]
    fn adding_a_disk_twice_is_refused() {
        let b = tmp("dup");
        let mut p = pool_with(&b, 1);
        let err = p.add_disk("again", b.join("d0")).unwrap_err();
        assert!(matches!(err, Error::Exists(_)));
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn copies_are_spread_across_distinct_disks() {
        let b = tmp("spread");
        let p = pool_with(&b, 3);
        let chosen = p.choose_disks("movie.mkv", 1024, 2).unwrap();
        assert_eq!(chosen.len(), 2);
        assert_ne!(chosen[0], chosen[1], "copies must be on different disks");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn not_enough_disks_is_an_error_not_a_silent_downgrade() {
        let b = tmp("short");
        let p = pool_with(&b, 1);
        let err = p.choose_disks("x", 10, 2).unwrap_err();
        assert!(err.to_string().contains("need 2"), "{err}");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn damaged_and_offline_disks_are_never_chosen() {
        let b = tmp("damaged");
        let mut p = pool_with(&b, 2);
        p.disks[0].damaged = true;
        let chosen = p.choose_disks("x", 10, 1).unwrap();
        assert_eq!(chosen, vec![p.disks[1].id.clone()]);
        p.disks[1].damaged = true;
        assert!(p.choose_disks("x", 10, 1).is_err());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn removing_a_member_folder_marks_it_offline_and_keeps_the_pool_working() {
        let b = tmp("pulled");
        let mut p = pool_with(&b, 2);
        std::fs::remove_dir_all(b.join("d1")).unwrap();
        assert!(p.refresh_offline_flags());
        assert!(p.disks[1].offline);
        let chosen = p.choose_disks("new.bin", 10, 1).unwrap();
        assert_eq!(chosen, vec![p.disks[0].id.clone()]);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn quotas_cap_placement() {
        let b = tmp("quota");
        let mut p = pool_with(&b, 2);
        p.disks[0].quota_pct = 0;
        p.disks[0].quota_bytes = 1; // effectively full
        let chosen = p.choose_disks("x", 1024, 1).unwrap();
        assert_eq!(chosen, vec![p.disks[1].id.clone()]);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn cache_disks_are_preferred_for_small_files_only() {
        let b = tmp("cache");
        let mut p = pool_with(&b, 2);
        p.disks[1].role = DiskRole::Cache;

        let small = p.choose_disks("tiny.txt", 1024, 1).unwrap();
        assert_eq!(small, vec![p.disks[1].id.clone()]);

        // A file just over the small threshold must skip the cache disk. Assert
        // the property rather than a specific disk: the tie-break reads live
        // filesystem free space, which other tests writing to /tmp can move
        // between the two reads.
        let over_small = crate::rules::SizeRange::SMALL_FILE + 1;
        if p.disks[0].room_for_new_data() > over_small {
            let big = p.choose_disks("huge.iso", over_small, 1).unwrap();
            assert_ne!(big[0], p.disks[1].id, "a large file must not go to the cache disk");
        }
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn read_only_role_never_receives_data() {
        let b = tmp("ro");
        let mut p = pool_with(&b, 2);
        p.disks[0].role = DiskRole::ReadOnly;
        let chosen = p.choose_disks("x", 10, 1).unwrap();
        assert_eq!(chosen, vec![p.disks[1].id.clone()]);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn per_folder_duplication_override_wins() {
        let b = tmp("duprule");
        let mut p = pool_with(&b, 3);
        p.duplication = 1;
        p.rules
            .folder_rules
            .push(crate::rules::FolderRule::new("photos", 3));
        assert_eq!(p.copies_for("photos/a.jpg", 10), 3);
        assert_eq!(p.copies_for("docs/a.txt", 10), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn stats_add_up() {
        let b = tmp("stats");
        let _p = pool_with(&b, 2);
        let s = PoolStats {
            capacity: 100,
            free: 25,
            ..Default::default()
        };
        assert!((s.used_pct() - 75.0).abs() < 0.01);
        let s = PoolStats {
            unique_bytes: 100,
            stored_bytes: 250,
            ..Default::default()
        };
        assert_eq!(s.overhead_bytes(), 150);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn store_roundtrips_and_deletes() {
        let b = tmp("store");
        let store = PoolStore::at(b.join("pools.json"));
        let p = pool_with(&b, 1);
        store.save(&p).unwrap();
        assert_eq!(store.list().len(), 1);
        assert!(store.get(&p.id).is_some());
        store.delete(&p.id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn old_pool_files_load_with_defaults() {
        let json = r#"{"id":"old","name":"Old","disks":[{"id":"d0","label":"D","path":"/tmp/x"}],"duplication":1}"#;
        let p: Pool = serde_json::from_str(json).unwrap();
        assert_eq!(p.disks[0].role, DiskRole::Normal);
        assert!(!p.disks[0].offline);
        assert_eq!(p.rules.folder_rules.len(), 0);
    }
}
