//! Fase 4: hybrid pool — members may be LocalPool or ClusterPool (hierarchical pooling).
use crate::{Result};
use super::StorageVolume;
pub struct HybridPool { pub name: String, pub members: Vec<Box<dyn StorageVolume>> }
impl HybridPool { pub fn new(name: impl Into<String>) -> Self { Self { name: name.into(), members: vec![] } } pub fn add(&mut self, m: Box<dyn StorageVolume>) { self.members.push(m); } }
impl StorageVolume for HybridPool {
 fn volume_name(&self) -> &str { &self.name }
 fn total_space(&self) -> u64 { self.members.iter().map(|m| m.total_space()).sum() }
 fn free_space(&self) -> u64 { self.members.iter().map(|m| m.free_space()).sum() }
 fn put_file(&self, rel: &str, data: &[u8]) -> Result<()> { let mut best: Option<&Box<dyn StorageVolume>> = None; for m in &self.members { if best.map_or(true, |b| m.free_space() > b.free_space()) { best = Some(m); } } best.expect("hybrid pool has members").put_file(rel, data) }
 fn get_file(&self, rel: &str) -> Result<Vec<u8>> { let mut last = None; for m in &self.members { match m.get_file(rel) { Ok(d) => return Ok(d), Err(e) => last = Some(e) } } Err(last.unwrap_or_else(|| crate::OmniError::NotFound(rel.into()))) }
}
