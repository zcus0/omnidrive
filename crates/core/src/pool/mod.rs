pub mod hybrid;
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A logical volume that can hold files (local pool, cluster, hybrid).
pub trait StorageVolume {
    fn volume_name(&self) -> &str;
    fn total_space(&self) -> u64;
    fn free_space(&self) -> u64;
    fn put_file(&self, rel: &str, data: &[u8]) -> Result<()>;
    fn get_file(&self, rel: &str) -> Result<Vec<u8>>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Disk { pub id: String, pub path: PathBuf, pub capacity: u64, pub damaged: bool }
impl Disk {
    pub fn used(&self) -> u64 { crate::walk_files(&self.path).iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum() }
    pub fn free(&self) -> u64 { self.capacity.saturating_sub(self.used()) }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacementRule { pub pattern: String, pub disk_ids: Vec<String> } // empty = any

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalPool { pub name: String, pub disks: Vec<Disk>, pub duplication: usize, pub rules: Vec<PlacementRule> }
impl LocalPool {
    pub fn new(name: impl Into<String>) -> Self { Self { name: name.into(), disks: vec![], duplication: 1, rules: vec![] } }
    pub fn add_disk(&mut self, id: impl Into<String>, path: impl Into<PathBuf>, capacity: u64) -> Result<()> { let p: PathBuf = path.into(); std::fs::create_dir_all(&p)?; self.disks.push(Disk { id: id.into(), path: p, capacity, damaged: false }); Ok(()) }
    pub fn remove_disk(&mut self, id: &str) { self.disks.retain(|d| d.id != id); }
    /// Balancing: healthy disks allowed by placement rules, sorted by free desc.
    pub fn choose_disks(&self, rel: &str, count: usize) -> Result<Vec<Disk>> {
        let file_name = rel.rsplit('/').next().unwrap_or(rel);
        let mut allowed: Vec<&Disk> = self.disks.iter().filter(|d| !d.damaged).collect();
        for r in &self.rules { if crate::glob_match(&r.pattern, file_name) && !r.ignored() { let f: Vec<&Disk> = allowed.iter().cloned().filter(|d| r.disk_ids.contains(&d.id)).collect(); if !f.is_empty() { allowed = f; } break; } }
        let mut v = allowed; v.sort_by_key(|d| std::cmp::Reverse(d.free()));
        if v.len() < count { return Err(OmniError::Invalid(format!("need {count} distinct healthy disks, have {}", v.len()))); }
        Ok(v.into_iter().take(count).cloned().collect())
    }
    pub fn copies_on(&self, rel: &str) -> Vec<String> { self.disks.iter().filter(|d| d.path.join(".omnipool").join(rel).exists()).map(|d| d.id.clone()).collect() }
}
trait RuleExt { fn ignored(&self) -> bool; }
impl RuleExt for PlacementRule { fn ignored(&self) -> bool { self.disk_ids.is_empty() } }

impl StorageVolume for LocalPool {
    fn volume_name(&self) -> &str { &self.name }
    fn total_space(&self) -> u64 { self.disks.iter().map(|d| d.capacity).sum() }
    fn free_space(&self) -> u64 { self.disks.iter().map(|d| d.free()).sum::<u64>() / self.duplication.max(1) as u64 }
    fn put_file(&self, rel: &str, data: &[u8]) -> Result<()> {
        let targets = self.choose_disks(rel, self.duplication.max(1))?;
        for d in targets { let p = d.path.join(".omnipool").join(rel); if let Some(par) = p.parent() { std::fs::create_dir_all(par)?; } std::fs::write(p, data)?; }
        Ok(())
    }
    fn get_file(&self, rel: &str) -> Result<Vec<u8>> { for d in &self.disks { let p = d.path.join(".omnipool").join(rel); if p.exists() { return Ok(std::fs::read(p)?); } } Err(OmniError::NotFound(rel.into())) }
}
#[cfg(test)] mod tests { use super::*; fn pool(n: usize, dup: usize) -> (LocalPool, Vec<PathBuf>) { let base = std::env::temp_dir().join(format!("omni-pool-{}-{}", std::process::id(), n)); let mut p = LocalPool::new("t"); p.duplication = dup; let mut roots = vec![]; for i in 0..n { let r = base.join(format!("d{i}")); p.add_disk(format!("d{i}"), r.clone(), 10_000).unwrap(); roots.push(r); } (p, roots) }
#[test] fn balancing_picks_freest(){ let (mut p, roots) = pool(2, 1); std::fs::create_dir_all(roots[0].join(".omnipool")).unwrap(); std::fs::write(roots[0].join(".omnipool/big"), vec![0u8; 9000]).unwrap(); // NOTE: used() walks whole disk incl .omnipool
 let chosen = p.choose_disks("x.txt", 1).unwrap(); assert_eq!(chosen[0].id, "d1"); p.disks.clear(); let _ = std::fs::remove_dir_all(roots[0].parent().unwrap()); }
#[test] fn duplication_x2(){ let (p, roots) = pool(3, 2); p.put_file("docs/a.txt", b"data").unwrap(); assert_eq!(p.copies_on("docs/a.txt").len(), 2); assert_eq!(p.get_file("docs/a.txt").unwrap(), b"data"); let _ = std::fs::remove_dir_all(roots[0].parent().unwrap()); }
#[test] fn placement_rule(){ let (mut p, roots) = pool(2, 1); p.rules.push(PlacementRule { pattern: "*.iso".into(), disk_ids: vec!["d1".into()] }); assert_eq!(p.choose_disks("film.iso", 1).unwrap()[0].id, "d1"); let _ = std::fs::remove_dir_all(roots[0].parent().unwrap()); } }
