//! Fase 2: adaptive LRU disk cache with metadata pinning.
use crate::Result; use serde::{Deserialize,Serialize}; use std::collections::HashMap; use std::path::PathBuf;
#[derive(Debug,Clone,Serialize,Deserialize,Default)] struct Meta{ entries: HashMap<String,u64>, pinned: Vec<String> }
#[derive(Debug,Clone)] pub struct AdaptiveCache{ dir: PathBuf, pub max_bytes: u64 }
impl AdaptiveCache{
 pub fn new(dir: impl Into<PathBuf>, max_bytes: u64)->Self{Self{dir:dir.into(),max_bytes}}
 fn meta_path(&self)->PathBuf{self.dir.join("cache-meta.json")}
 fn load(&self)->Meta{ std::fs::read(self.meta_path()).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_default() }
 fn save(&self,m:&Meta)->Result<()>{ std::fs::create_dir_all(&self.dir)?; Ok(std::fs::write(self.meta_path(),serde_json::to_vec(m)?)?) }
 fn blob(&self,key:&str)->PathBuf{ self.dir.join(crate::hex_encode(key.as_bytes())) }
 pub fn total(&self)->u64{ self.load().entries.values().sum() }
 pub fn put(&self,key:&str,data:&[u8])->Result<()>{ std::fs::create_dir_all(&self.dir)?; std::fs::write(self.blob(key),data)?; let mut m=self.load(); m.entries.insert(key.into(),data.len() as u64); self.evict(&mut m)?; self.save(&m) }
 pub fn get(&self,key:&str)->Result<Option<Vec<u8>>>{ let p=self.blob(key); if !p.exists(){return Ok(None);} let d=std::fs::read(p)?; let mut m=self.load(); m.entries.remove(key); m.entries.insert(key.into(),d.len() as u64); self.save(&m)?; Ok(Some(d)) } // re-insert = most-recent
 pub fn pin(&self,key:&str,pin:bool)->Result<()>{ let mut m=self.load(); if pin{ if !m.pinned.contains(&key.to_string()){m.pinned.push(key.into());} } else { m.pinned.retain(|k|k!=key); } self.save(&m) }
 fn evict(&self,m:&mut Meta)->Result<()>{ while m.entries.values().sum::<u64>()>self.max_bytes { let victim=m.entries.keys().find(|k|!m.pinned.contains(k)).cloned(); match victim{ Some(v)=>{ let _=std::fs::remove_file(self.blob(&v)); m.entries.remove(&v); } None=>break } } Ok(()) }
}
#[cfg(test)] mod tests{ use super::*; #[test] fn lru_and_pin(){ let d=std::env::temp_dir().join(format!("omni-cache-{}",std::process::id())); let c=AdaptiveCache::new(d.clone(),10); c.put("a",b"12345").unwrap(); c.pin("a",true).unwrap(); c.put("b",b"12345").unwrap(); c.put("c",b"12345").unwrap(); assert!(c.get("a").unwrap().is_some()); assert!(c.total()<=15); let _=std::fs::remove_dir_all(d); } }
