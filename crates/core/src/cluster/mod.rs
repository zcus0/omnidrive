//! Fase 2: ClusterPool — many providers as one logical volume. Mapping persisted as JSON.
use crate::{OmniError, Result}; use crate::cloud::StorageProvider; use crate::pool::StorageVolume; use serde::{Deserialize, Serialize}; use std::collections::BTreeMap; use std::path::PathBuf;
#[derive(Debug, Default, Serialize, Deserialize)] struct Mapping { files: BTreeMap<String, Vec<String>> } // rel -> provider names
pub struct ClusterPool { pub name: String, pub providers: Vec<Box<dyn StorageProvider>>, pub mapping_path: PathBuf, pub redundancy: usize }
impl ClusterPool {
 pub fn new(name: impl Into<String>, mapping_path: impl Into<PathBuf>) -> Self { Self { name: name.into(), providers: vec![], mapping_path: mapping_path.into(), redundancy: 1 } }
 pub fn add(&mut self, p: Box<dyn StorageProvider>) { self.providers.push(p); }
 fn load(&self) -> Mapping { std::fs::read(&self.mapping_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
 fn save(&self, m: &Mapping) -> Result<()> { if let Some(par) = self.mapping_path.parent() { std::fs::create_dir_all(par)?; } Ok(std::fs::write(&self.mapping_path, serde_json::to_vec_pretty(m)?)?) }
 fn by_name(&self, n: &str) -> Option<&Box<dyn StorageProvider>> { self.providers.iter().find(|p| p.name() == n) }
 pub fn info(&self) -> (u64, u64, usize) { (self.providers.iter().map(|p| p.total_space()).sum(), self.providers.iter().map(|p| p.free_space()).sum(), self.providers.len()) }
}
impl StorageVolume for ClusterPool {
 fn volume_name(&self) -> &str { &self.name }
 fn total_space(&self) -> u64 { self.info().0 }
 fn free_space(&self) -> u64 { self.info().1 }
 fn put_file(&self, rel: &str, data: &[u8]) -> Result<()> { if self.providers.is_empty() { return Err(OmniError::Invalid("cluster has no providers".into())); } let mut idx: Vec<usize> = (0..self.providers.len()).collect(); idx.sort_by_key(|&i| std::cmp::Reverse(self.providers[i].free_space())); let n = self.redundancy.max(1).min(self.providers.len()); let mut names = vec![]; for &i in idx.iter().take(n) { self.providers[i].write(rel, data)?; names.push(self.providers[i].name().to_string()); } let mut m = self.load(); m.files.insert(rel.into(), names); self.save(&m) }
 fn get_file(&self, rel: &str) -> Result<Vec<u8>> { let m = self.load(); if let Some(names) = m.files.get(rel) { for n in names { if let Some(p) = self.by_name(n) { if let Ok(d) = p.read(rel) { return Ok(d); } } } } // fallback: try all
  for p in &self.providers { if let Ok(d) = p.read(rel) { return Ok(d); } } Err(OmniError::NotFound(rel.into())) }
}
#[cfg(test)] mod tests { use super::*; use crate::cloud::LocalProvider; #[test] fn distribution_and_redundancy(){ let base=std::env::temp_dir().join(format!("omni-cl-{}",std::process::id())); let mut c=ClusterPool::new("cl", base.join("map.json")); c.redundancy=2; c.add(Box::new(LocalProvider::new("p1",base.join("p1"),500))); c.add(Box::new(LocalProvider::new("p2",base.join("p2"),10_000))); c.put_file("x.txt",b"clustered").unwrap(); // freest first = p2, second = p1
  assert_eq!(c.get_file("x.txt").unwrap(),b"clustered"); assert!(base.join("p2/x.txt").exists() && base.join("p1/x.txt").exists()); let (t,f,n)=c.info(); assert_eq!((t,n),(10_500,2)); assert!(f<10_500); let _=std::fs::remove_dir_all(base); } }

// ---------- Persisted cluster configuration ----------
use crate::store;
use crate::sources::SourceKind;

/// One member of a cluster volume.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterMember {
    pub id: String,
    pub label: String,
    /// Local folder path or cloud remote name.
    pub target: String,
    pub kind: SourceKind,
}

/// A cluster: several accounts/folders presented as one volume.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterConfig {
    pub id: String,
    pub name: String,
    pub members: Vec<ClusterMember>,
    /// Copies kept per file across members.
    pub redundancy: usize,
}

impl ClusterConfig {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: format!("cl-{}", name.to_lowercase().replace(' ', "-")),
            name,
            members: Vec::new(),
            redundancy: 1,
        }
    }
}

/// CRUD over cluster configurations (`clusters.json`).
#[derive(Debug, Clone, Default)]
pub struct ClusterStore {
    path: std::path::PathBuf,
}

impl ClusterStore {
    pub fn new() -> Self {
        Self { path: store::data_dir().join("clusters.json") }
    }

    pub fn at(path: std::path::PathBuf) -> Self {
        Self { path }
    }

    pub fn list(&self) -> Vec<ClusterConfig> {
        store::read_json::<Vec<ClusterConfig>>(&self.path).unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<ClusterConfig> {
        self.list().into_iter().find(|c| c.id == id)
    }

    pub fn save(&self, cfg: &ClusterConfig) -> crate::Result<()> {
        let mut list = self.list();
        match list.iter_mut().find(|c| c.id == cfg.id) {
            Some(slot) => *slot = cfg.clone(),
            None => list.push(cfg.clone()),
        }
        store::write_json(&self.path, &list)
    }

    pub fn delete(&self, id: &str) -> crate::Result<()> {
        let mut list = self.list();
        list.retain(|c| c.id != id);
        store::write_json(&self.path, &list)
    }

    /// Build a live cluster volume from a stored configuration.
    pub fn build(&self, cfg: &ClusterConfig) -> crate::Result<ClusterPool> {
        let map = store::data_dir().join("clusters").join(format!("{}.json", cfg.id));
        let mut pool = ClusterPool::new(&cfg.name, map);
        pool.redundancy = cfg.redundancy.max(1);
        for m in &cfg.members {
            match m.kind {
                SourceKind::Remote => pool.add(Box::new(crate::cloud::RcloneProvider::new(&m.target))),
                _ => {
                    let path = std::path::PathBuf::from(&m.target);
                    std::fs::create_dir_all(&path)?;
                    let cap = crate::fsutil::space(&path).map(|(t, _)| t).unwrap_or(0);
                    pool.add(Box::new(crate::cloud::LocalProvider::new(
                        m.label.clone(),
                        path,
                        cap,
                    )));
                }
            }
        }
        Ok(pool)
    }
}

#[cfg(test)]
mod cluster_store_tests {
    use super::*;

    #[test]
    fn cluster_store_roundtrip_and_build() {
        let dir = std::env::temp_dir().join(format!("omni-clstore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = ClusterStore::at(dir.join("clusters.json"));
        let mut cfg = ClusterConfig::new("Backup");
        cfg.members.push(ClusterMember {
            id: "m1".into(),
            label: "Member 1".into(),
            target: dir.join("m1").to_string_lossy().to_string(),
            kind: SourceKind::Local,
        });
        store.save(&cfg).unwrap();
        assert_eq!(store.list().len(), 1);
        let built = store.build(&store.get(&cfg.id).unwrap()).unwrap();
        assert_eq!(built.providers.len(), 1);
        store.delete(&cfg.id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
