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
