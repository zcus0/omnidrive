pub mod cache; pub mod config; pub mod crypto;
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry { pub path: String, pub size: u64, pub is_dir: bool, pub modified_secs: Option<u64>, pub hash: Option<String> }

/// Abstraction over any storage backend. Cloud impls must be metadata-only
/// for analyzer use (list/stat never download file bodies).
pub trait StorageProvider {
    fn name(&self) -> &str;
    fn list(&self, prefix: &str) -> Result<Vec<Entry>>;
    fn stat(&self, path: &str) -> Result<Entry>;
    fn read(&self, path: &str) -> Result<Vec<u8>>;
    fn write(&self, path: &str, data: &[u8]) -> Result<()>;
    fn delete(&self, path: &str) -> Result<()>;
    fn total_space(&self) -> u64;
    fn free_space(&self) -> u64;
    fn list_all(&self) -> Result<Vec<Entry>> { self.list("") }
}

// ---------- LocalProvider ----------
#[derive(Debug, Clone)]
pub struct LocalProvider { name: String, root: PathBuf, capacity: u64 }
impl LocalProvider {
    pub fn new(name: impl Into<String>, root: impl Into<PathBuf>, capacity: u64) -> Self { Self { name: name.into(), root: root.into(), capacity } }
    pub fn root(&self) -> &Path { &self.root }
    fn full(&self, p: &str) -> PathBuf { self.root.join(p.trim_start_matches('/')) }
    pub fn used(&self) -> u64 { crate::walk_files(&self.root).iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum() }
}
impl StorageProvider for LocalProvider {
    fn name(&self) -> &str { &self.name }
    fn list(&self, prefix: &str) -> Result<Vec<Entry>> {
        let base = self.full(prefix); let mut out = Vec::new();
        if base.is_file() { return Ok(vec![self.stat(prefix)?]); }
        for e in std::fs::read_dir(&base).map_err(|e| OmniError::NotFound(format!("{prefix}: {e}")))? {
            let e = e?; let p = e.path(); let md = e.metadata()?;
            let rel = p.strip_prefix(&self.root).unwrap().to_string_lossy().replace('\\', "/");
            out.push(Entry { path: rel, size: if md.is_dir() { 0 } else { md.len() }, is_dir: md.is_dir(), modified_secs: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()), hash: None });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path)); Ok(out)
    }
    fn stat(&self, path: &str) -> Result<Entry> { let p = self.full(path); let md = std::fs::metadata(&p).map_err(|e| OmniError::NotFound(format!("{path}: {e}")))?; Ok(Entry { path: path.into(), size: md.len(), is_dir: md.is_dir(), modified_secs: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()), hash: None }) }
    fn read(&self, path: &str) -> Result<Vec<u8>> { Ok(std::fs::read(self.full(path))?) }
    fn write(&self, path: &str, data: &[u8]) -> Result<()> { let p = self.full(path); if let Some(par) = p.parent() { std::fs::create_dir_all(par)?; } Ok(std::fs::write(p, data)?) }
    fn delete(&self, path: &str) -> Result<()> { let p = self.full(path); if p.is_dir() { std::fs::remove_dir_all(p)?; } else { std::fs::remove_file(p)?; } Ok(()) }
    fn total_space(&self) -> u64 { self.capacity }
    fn free_space(&self) -> u64 { self.capacity.saturating_sub(self.used()) }
    fn list_all(&self) -> Result<Vec<Entry>> { Ok(crate::walk_files(&self.root).iter().map(|p| { let md = p.metadata().unwrap(); Entry { path: p.strip_prefix(&self.root).unwrap().to_string_lossy().replace('\\', "/"), size: md.len(), is_dir: false, modified_secs: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()), hash: None } }).collect()) }
}

// ---------- RcloneProvider (subprocess, no OAuth of our own) ----------
#[derive(Debug, Clone)]
pub struct RcloneProvider { name: String, remote: String, bin: String }
impl RcloneProvider {
    pub fn new(remote: impl Into<String>) -> Self { let r = remote.into(); let bin = crate::tools::rclone_bin().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "rclone".into()); Self { name: r.clone(), remote: r, bin } }
    pub fn bin(&self) -> &str { &self.bin }
    fn run(&self, args: &[&str]) -> Result<String> {
        let mut cmd = Command::new(&self.bin); cmd.args(args);
        for (k, v) in crate::tools::rclone_env() { cmd.env(k, v); }
        let out = cmd.output().map_err(|e| OmniError::External(format!("rclone not runnable ({e}); the bundled rclone should sit next to the app — check Settings > Diagnose")))?;
        if !out.status.success() { return Err(OmniError::External(format!("rclone {:?} failed: {}", args.first(), String::from_utf8_lossy(&out.stderr)))); }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
    fn target(&self, p: &str) -> String { format!("{}:{}", self.remote, p.trim_start_matches('/')) }
    /// (total, free) bytes of the remote, straight from the provider.
    fn about(&self) -> Result<(u64, u64)> {
        let txt = self.run(&["about", "--json", &self.remote])?;
        #[derive(Deserialize)] struct A { #[serde(default)] total: u64, #[serde(default)] free: u64 }
        let a: A = serde_json::from_str(&txt)?;
        Ok((a.total, a.free))
    }
}
impl StorageProvider for RcloneProvider {
    fn name(&self) -> &str { &self.name }
    fn list(&self, prefix: &str) -> Result<Vec<Entry>> {
        // --hash asks the provider for its own checksum: no download, no local hashing
        let txt = self.run(&["lsjson", "--recursive", "--hash", &self.target(prefix)])?;
        #[derive(Deserialize)] struct H {
            #[serde(rename="md5", default)] md5: Option<String>,
            #[serde(rename="sha1", default)] sha1: Option<String>,
            #[serde(rename="sha256", default)] sha256: Option<String>,
        }
        #[derive(Deserialize)] struct R {
            #[serde(rename="Path")] path: String,
            #[serde(rename="Size")] size: i64,
            #[serde(rename="IsDir")] is_dir: bool,
            #[serde(rename="ModTime", default)] mod_time: Option<String>,
            #[serde(rename="Hashes", default)] hashes: Option<H>,
        }
        let raw: Vec<R> = serde_json::from_str(&txt)?;
        Ok(raw.into_iter().map(|r| Entry {
            path: r.path,
            size: if r.size < 0 { 0 } else { r.size as u64 },
            is_dir: r.is_dir,
            modified_secs: r.mod_time.as_deref().and_then(crate::rfc3339_to_unix),
            hash: r.hashes.and_then(|h| h.md5.or(h.sha1).or(h.sha256)),
        }).collect())
    }
    fn stat(&self, path: &str) -> Result<Entry> { self.list(path)?.into_iter().next().ok_or_else(|| OmniError::NotFound(path.into())) }
    fn read(&self, path: &str) -> Result<Vec<u8>> { let tmp = std::env::temp_dir().join(format!("omni-{}-{}", std::process::id(), path.replace('/', "_"))); self.run(&["copyto", &self.target(path), &tmp.to_string_lossy()])?; let d = std::fs::read(&tmp)?; let _ = std::fs::remove_file(tmp); Ok(d) }
    fn write(&self, path: &str, data: &[u8]) -> Result<()> { let tmp = std::env::temp_dir().join(format!("omni-up-{}-{}", std::process::id(), path.replace('/', "_"))); std::fs::write(&tmp, data)?; let r = self.run(&["copyto", &tmp.to_string_lossy(), &self.target(path)]); let _ = std::fs::remove_file(tmp); r.map(|_| ()) }
    fn delete(&self, path: &str) -> Result<()> { self.run(&["deletefile", &self.target(path)]).map(|_| ()) }
    fn total_space(&self) -> u64 { self.about().map(|(t, _)| t).unwrap_or(0) }
    fn free_space(&self) -> u64 { self.about().map(|(_, f)| f).unwrap_or(0) } // 0 when the provider has no quota info
}
/// Names of the configured remotes (without the trailing colon).
pub fn rclone_remotes() -> Vec<String> {
    crate::sources::discover_rclone_remotes()
        .into_iter()
        .map(|s| s.target)
        .collect()
}

#[cfg(test)] mod tests { use super::*; #[test] fn local_roundtrip(){ let d=std::env::temp_dir().join(format!("omni-lp-{}",std::process::id())); let p=LocalProvider::new("t",d.clone(),1000); p.write("a/b.txt",b"hello").unwrap(); assert_eq!(p.read("a/b.txt").unwrap(),b"hello"); assert_eq!(p.stat("a/b.txt").unwrap().size,5); assert!(p.free_space()<1000); p.delete("a/b.txt").unwrap(); let _=std::fs::remove_dir_all(d); }
#[test] fn rclone_missing_is_graceful(){ let p=RcloneProvider::new("nope"); let e=p.list(""); assert!(e.is_err()); } }
