
//! File logger with simple rotation. Full log read/export is Dev-gated.
use crate::license::{Feature, FeatureGate};
use crate::{OmniError, Result};
use std::path::{Path, PathBuf};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level { Debug=0, Info=1, Warn=2, Error=3 }
impl Level { pub fn name(&self)->&'static str{ match self{Self::Debug=>"DEBUG",Self::Info=>"INFO",Self::Warn=>"WARN",Self::Error=>"ERROR"} } pub fn parse(s:&str)->Self{ match s.to_ascii_uppercase().as_str(){ "DEBUG"=>Self::Debug,"WARN"=>Self::Warn,"ERROR"=>Self::Error,_=>Self::Info } } }
pub struct Logger { pub path: PathBuf, pub max_bytes: u64, pub keep: usize, pub min_level: Level }
impl Logger {
    pub fn new(path: impl Into<PathBuf>) -> Self { Self{ path: path.into(), max_bytes: 1_000_000, keep: 3, min_level: Level::Info } }
    pub fn with_opts(path: impl Into<PathBuf>, max_bytes: u64, keep: usize, min_level: Level) -> Self { Self{ path: path.into(), max_bytes, keep, min_level } }
    fn rotate(&self) -> Result<()> {
        for i in (1..self.keep).rev() { let a=self.path.with_extension(format!("log.{i}")); let b=self.path.with_extension(format!("log.{}", i+1)); if a.exists(){ let _=std::fs::rename(a,b); } }
        if self.path.exists(){ let _=std::fs::rename(&self.path, self.path.with_extension("log.1")); }
        Ok(())
    }
    pub fn log(&self, level: Level, msg: &str) -> Result<()> {
        if level < self.min_level { return Ok(()); }
        if let Some(p)=self.path.parent(){ std::fs::create_dir_all(p)?; }
        if self.path.metadata().map(|m| m.len()).unwrap_or(0) >= self.max_bytes { self.rotate()?; }
        use std::io::Write; let mut f=std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        writeln!(f, "{now} [{}] {msg}", level.name())?; Ok(())
    }
    pub fn info(&self, msg:&str)->Result<()>{ self.log(Level::Info, msg) }
}
pub fn read_recent_logs(path: &Path, n: usize) -> Result<Vec<String>> {
    let t = std::fs::read_to_string(path).map_err(|e| OmniError::NotFound(format!("log {}: {e}", path.display())))?;
    let mut lines: Vec<String> = t.lines().map(|s| s.to_string()).collect();
    if lines.len() > n { lines = lines.split_off(lines.len()-n); }
    Ok(lines)
}
/// Dev-only: full log access for normal users is intentionally denied.
pub fn read_logs_gated(gate: &FeatureGate, path: &Path, n: usize) -> Result<Vec<String>> { gate.require(Feature::Logs)?; read_recent_logs(path, n) }
pub fn export_logs(gate: &FeatureGate, src: &Path, dest: &Path) -> Result<u64> {
    gate.require(Feature::Logs)?;
    if let Some(p)=dest.parent(){ std::fs::create_dir_all(p)?; }
    Ok(std::fs::copy(src, dest)?)
}
#[cfg(test)] mod tests {
    use super::*; use crate::license::Tier;
    #[test] fn write_read_and_gate(){
        let dir=std::env::temp_dir().join(format!("omni-log-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
        let path=dir.join("app.log"); let _=std::fs::remove_file(&path);
        let lg=Logger::with_opts(path.clone(), 1_000_000, 3, Level::Debug);
        lg.log(Level::Debug, "hello-debug").unwrap(); lg.info("hello-info").unwrap();
        let lines=read_recent_logs(&path, 10).unwrap(); assert_eq!(lines.len(), 2); assert!(lines[1].contains("hello-info"));
        assert!(read_logs_gated(&FeatureGate::new(Tier::Premium), &path, 10).is_err());
        assert!(read_logs_gated(&FeatureGate::new(Tier::Dev), &path, 10).is_ok());
        let dest=dir.join("export.log"); assert!(export_logs(&FeatureGate::new(Tier::Dev), &path, &dest).is_ok()); assert!(dest.exists());
        let _=std::fs::remove_dir_all(dir);
    }
}
