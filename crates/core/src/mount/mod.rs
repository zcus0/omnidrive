//! Fase 2: Live Drive mount abstraction.
//! REALITY (honest stub): mounting needs a kernel/filesystem driver per OS —
//! Windows: WinFsp, Linux: FUSE3 (/dev/fuse), macOS: macFUSE or FUSE-T.
//! This crate defines the trait + a stub backend that ALWAYS errors clearly.
use crate::{OmniError, Result}; use crate::cloud::StorageProvider; use std::path::PathBuf;
pub struct MountPoint { pub provider_name: String, pub mount_path: PathBuf, pub read_only: bool, pub cache_bytes: u64 }
pub trait MountBackend { fn backend_name(&self) -> &str; fn is_available(&self) -> bool; fn mount(&self, provider: &dyn StorageProvider, mp: &MountPoint) -> Result<()>; fn unmount(&self, mp: &MountPoint) -> Result<()>; }
pub fn required_driver() -> &'static str { if cfg!(target_os="windows") { "WinFsp (https://winfsp.dev) — not bundled" } else if cfg!(target_os="macos") { "macFUSE or FUSE-T — not bundled, requires user install + system extension approval" } else { "FUSE3 / /dev/fuse — install libfuse3 and fusermount3" } }
pub struct StubMountBackend;
impl MountBackend for StubMountBackend {
 fn backend_name(&self) -> &str { if cfg!(target_os="windows") { "WinFsp" } else { "FUSE" } }
 fn is_available(&self) -> bool { false }
 fn mount(&self, provider: &dyn StorageProvider, mp: &MountPoint) -> Result<()> { Err(OmniError::NotImplemented(format!("mount of '{}' at {} requires {} — mount backend is a stub in v0.1, use Explorer/CLI instead", provider.name(), mp.mount_path.display(), required_driver()))) }
 fn unmount(&self, _mp: &MountPoint) -> Result<()> { Err(OmniError::NotImplemented("nothing mounted by stub backend".into())) }
}
#[cfg(test)] mod tests { use super::*; use crate::cloud::LocalProvider; #[test] fn stub_is_honest(){ let b=StubMountBackend; assert!(!b.is_available()); let p=LocalProvider::new("t","/tmp",0); let e=b.mount(&p,&MountPoint{provider_name:"t".into(),mount_path:"/tmp/mnt".into(),read_only:true,cache_bytes:0}); assert!(matches!(e, Err(OmniError::NotImplemented(_)))); } }

// ---------- RcloneMountBackend (v0.2): REAL mount via `rclone mount` ----------
// rclone itself uses WinFsp on Windows and FUSE on Linux/macOS, so this is
// the real cross-platform mount path without writing kernel drivers.
// The child process is managed: PID + state are persisted to a JSON file.
use serde::{Deserialize, Serialize};
use std::path::PathBuf as PB;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MountRecord { pub remote: String, pub mount_point: String, pub pid: u32, pub started_unix: u64, pub cache_dir: String }
#[derive(Debug, Clone)]
pub struct RcloneMountBackend { pub bin: String, pub state_path: PB, pub cache_root: PB }
impl RcloneMountBackend {
    pub fn new(state_path: PB, cache_root: PB) -> Self { Self{ bin: "rclone".into(), state_path, cache_root } }
    pub fn with_bin(mut self, bin: impl Into<String>) -> Self { self.bin = bin.into(); self }
    pub fn rclone_available(&self) -> bool { std::process::Command::new(&self.bin).arg("version").output().map(|o| o.status.success()).unwrap_or(false) }
    pub fn validate_args(remote: &str, mount_point: &str) -> Result<()> {
        if remote.trim().is_empty() || mount_point.trim().is_empty() { return Err(OmniError::Invalid("remote and mount_point must not be empty".into())); }
        if remote.contains([';', '|', '&', '`', '$', '\n']) || mount_point.contains([';', '|', '&', '`', '\n']) { return Err(OmniError::Invalid("illegal shell characters in mount arguments".into())); }
        Ok(())
    }
    pub fn build_args(&self, remote: &str, mount_point: &str) -> Vec<String> {
        vec!["mount".into(), format!("{}:", remote.trim_end_matches(':')), mount_point.into(), "--vfs-cache-mode".into(), "full".into(), "--cache-dir".into(), self.cache_root.to_string_lossy().into_owned()]
    }
    pub fn list_mounts(&self) -> Vec<MountRecord> { std::fs::read_to_string(&self.state_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
    fn save(&self, recs: &[MountRecord]) -> Result<()> { if let Some(p)=self.state_path.parent(){ std::fs::create_dir_all(p)?; } Ok(std::fs::write(&self.state_path, serde_json::to_string_pretty(recs)?)?) }
    /// License gate for mounts: Free = max 1 active mount.
    pub fn check_mount_allowed(&self, gate: &crate::license::FeatureGate) -> Result<()> { gate.check_mounts(self.list_mounts().len()).map_err(|e| OmniError::Invalid(e.to_string())) }
    pub fn mount_remote(&self, remote: &str, mount_point: &str) -> Result<MountRecord> {
        Self::validate_args(remote, mount_point)?;
        if !self.rclone_available() { return Err(OmniError::External(format!("rclone not found/runnable (bin='{}'); install rclone — on Windows also install WinFsp, on Linux/macOS FUSE — then configure remotes with `rclone config`", self.bin))); }
        std::fs::create_dir_all(mount_point)?; std::fs::create_dir_all(&self.cache_root)?;
        let args = self.build_args(remote, mount_point);
        let child = std::process::Command::new(&self.bin).args(&args).spawn().map_err(|e| OmniError::External(format!("failed to spawn rclone mount: {e}")))?;
        let rec = MountRecord{ remote: remote.trim_end_matches(':').into(), mount_point: mount_point.into(), pid: child.id(), started_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), cache_dir: self.cache_root.to_string_lossy().into_owned() };
        let mut recs = self.list_mounts(); recs.push(rec.clone()); self.save(&recs)?; Ok(rec)
    }
    pub fn unmount(&self, mount_point: &str) -> Result<()> {
        let mut recs = self.list_mounts(); let before = recs.len();
        recs.retain(|r| { if r.mount_point == mount_point {
            #[cfg(windows)] { let _ = std::process::Command::new("taskkill").args(["/PID", &r.pid.to_string(), "/F"]).output(); }
            #[cfg(not(windows))] { let _ = std::process::Command::new("kill").arg(r.pid.to_string()).output(); }
            // Windows note: killing rclone unmounts the WinFsp drive; a clean
            // alternative is closing rclone from the tray/Task Manager.
            false } else { true } });
        if recs.len() == before { return Err(OmniError::NotFound(format!("no managed mount at {mount_point}"))); }
        self.save(&recs)
    }
}
#[cfg(test)] mod rclone_tests {
    use super::*;
    #[test] fn missing_rclone_graceful_and_args(){
        let dir = std::env::temp_dir().join(format!("omni-mnt-{}", std::process::id()));
        let b = RcloneMountBackend::new(dir.join("mounts.json"), dir.join("cache")).with_bin("/nonexistent/rclone-xyz-123");
        assert!(!b.rclone_available());
        let args = b.build_args("gdrive", "/tmp/mnt"); assert!(args.contains(&"--vfs-cache-mode".to_string())); assert!(args.contains(&"full".to_string())); assert_eq!(args[1], "gdrive:");
        let e = b.mount_remote("gdrive", "/tmp/mnt"); assert!(matches!(e, Err(OmniError::External(_))), "{e:?}");
        assert!(RcloneMountBackend::validate_args("", "/tmp").is_err()); assert!(RcloneMountBackend::validate_args("a;b", "/tmp").is_err());
        assert!(b.list_mounts().is_empty());
    }
    #[test] fn free_mount_limit_one(){
        let dir = std::env::temp_dir().join(format!("omni-mnt2-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
        let b = RcloneMountBackend::new(dir.join("mounts.json"), dir.join("cache"));
        let gate = crate::license::FeatureGate::new(crate::license::Tier::Free);
        assert!(b.check_mount_allowed(&gate).is_ok());
        b.save(&[MountRecord{remote:"g".into(),mount_point:"/tmp/x".into(),pid:999999,cache_dir:"".into(),started_unix:0}]).unwrap();
        assert!(b.check_mount_allowed(&gate).is_err());
        let _=std::fs::remove_dir_all(dir);
    }
}
