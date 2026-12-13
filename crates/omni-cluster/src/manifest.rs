//! The durable record of where each file lives.
//!
//! Without this a cluster is just a pile of accounts; with it, a file can be
//! found on whichever member holds it and rebuilt when one disappears.

use omni_core::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Where one logical file lives.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileMapping {
    pub path: String,
    pub size: u64,
    pub modified: u64,
    /// Member ids holding a copy, in write order.
    pub members: Vec<String>,
    /// Set when the body is encrypted with the cluster key.
    #[serde(default)]
    pub encrypted: bool,
}

impl FileMapping {
    pub fn is_degraded(&self, want: u8) -> bool {
        (self.members.len() as u8) < want
    }
}

/// The whole cluster's file table, persisted next to the config.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    /// Bumped when the shape changes so an old manifest is rebuilt.
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default)]
    pub files: BTreeMap<String, FileMapping>,
    #[serde(default)]
    pub built_unix: u64,
}

fn version() -> u32 {
    1
}

impl Manifest {
    pub fn new() -> Self {
        Self {
            version: version(),
            ..Default::default()
        }
    }

    pub fn add(&mut self, path: &str, member: &str, size: u64, modified: u64) {
        let e = self.files.entry(path.to_string()).or_insert_with(|| FileMapping {
            path: path.to_string(),
            size,
            modified,
            members: Vec::new(),
            encrypted: false,
        });
        e.size = size;
        if modified > e.modified {
            e.modified = modified;
        }
        if !e.members.iter().any(|m| m == member) {
            e.members.push(member.to_string());
        }
    }

    pub fn remove_copy(&mut self, path: &str, member: &str) {
        if let Some(e) = self.files.get_mut(path) {
            e.members.retain(|m| m != member);
            if e.members.is_empty() {
                self.files.remove(path);
            }
        }
    }

    pub fn remove_path(&mut self, path: &str) {
        self.files.remove(path);
    }

    pub fn get(&self, path: &str) -> Option<&FileMapping> {
        self.files.get(path)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Total unique bytes and total stored bytes (counting every copy).
    pub fn totals(&self) -> (u64, u64) {
        let unique: u64 = self.files.values().map(|f| f.size).sum();
        let stored: u64 = self
            .files
            .values()
            .map(|f| f.size.saturating_mul(f.members.len() as u64))
            .sum();
        (unique, stored)
    }

    /// Files that cannot be written because no member has room for them.
    pub fn degraded(&self, redundancy: u8) -> Vec<&FileMapping> {
        self.files
            .values()
            .filter(|f| f.is_degraded(redundancy))
            .collect()
    }
}

/// Where a cluster's manifest is kept.
#[derive(Debug, Clone)]
pub struct ManifestStore {
    path: PathBuf,
}

impl ManifestStore {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn for_cluster(id: &str) -> Self {
        Self::at(omni_core::paths::sub("clusters").join(format!(
            "{}.json",
            omni_core::paths::safe_name(id)
        )))
    }

    pub fn load(&self) -> Manifest {
        let m: Manifest = omni_core::store::read_or_default(&self.path);
        if m.version != version() {
            // An old manifest cannot be trusted; the caller rebuilds it.
            return Manifest::new();
        }
        m
    }

    pub fn save(&self, m: &Manifest) -> Result<()> {
        omni_core::store::write_json(&self.path, m)
    }

    pub fn delete(&self) -> Result<()> {
        let _ = std::fs::remove_file(&self.path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_the_same_member_twice_does_not_double_count() {
        let mut m = Manifest::new();
        m.add("a.txt", "acct1", 10, 100);
        m.add("a.txt", "acct1", 10, 100);
        assert_eq!(m.get("a.txt").unwrap().members.len(), 1);
        m.add("a.txt", "acct2", 10, 100);
        assert_eq!(m.get("a.txt").unwrap().members.len(), 2);
    }

    #[test]
    fn removing_the_last_copy_drops_the_file() {
        let mut m = Manifest::new();
        m.add("a.txt", "acct1", 10, 1);
        m.add("a.txt", "acct2", 10, 1);
        m.remove_copy("a.txt", "acct1");
        assert!(m.get("a.txt").is_some());
        m.remove_copy("a.txt", "acct2");
        assert!(m.get("a.txt").is_none());
    }

    #[test]
    fn totals_count_every_copy() {
        let mut m = Manifest::new();
        m.add("big.bin", "a", 100, 1);
        m.add("big.bin", "b", 100, 1);
        m.add("small.txt", "a", 5, 1);
        let (unique, stored) = m.totals();
        assert_eq!(unique, 105);
        assert_eq!(stored, 205);
    }

    #[test]
    fn degraded_files_are_the_ones_short_of_copies() {
        let mut m = Manifest::new();
        m.add("single", "a", 1, 1);
        m.add("double", "a", 1, 1);
        m.add("double", "b", 1, 1);
        assert_eq!(m.degraded(2).len(), 1);
        assert!(m.degraded(1).is_empty());
    }

    #[test]
    fn store_roundtrips_and_rejects_old_versions() {
        let d = std::env::temp_dir().join(format!("omni-man-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = ManifestStore::at(d.join("m.json"));
        let mut m = Manifest::new();
        m.add("a", "acct", 5, 1);
        store.save(&m).unwrap();
        assert_eq!(store.load().len(), 1);

        // A manifest from an older schema must not be trusted.
        let mut old = m.clone();
        old.version = 99;
        omni_core::store::write_json(&d.join("m.json"), &old).unwrap();
        assert!(store.load().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_manifest_that_was_never_written_loads_empty() {
        let store = ManifestStore::at("/definitely/not/here.json");
        assert!(store.load().is_empty());
    }
}
