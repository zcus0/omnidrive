//! Starting, tracking and stopping mounts.
//!
//! A mount outlives the call that created it, so the session lives in a registry
//! owned by the service. Records are persisted so a mount can be restored at
//! startup — a cloud folder the user relies on should be there after a reboot.

use omni_core::Result;
use omni_vfs::{BackendKind, Vfs};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

/// What was mounted, where, and how.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountRecord {
    pub id: String,
    pub backend: String,
    pub backend_name: String,
    pub remote_path: String,
    pub mountpoint: PathBuf,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub cache_bytes: u64,
    #[serde(default)]
    pub persist: bool,
    #[serde(default)]
    pub created_unix: u64,
    #[serde(default)]
    pub kind: Option<BackendKind>,
}

impl MountRecord {
    pub fn display_remote(&self) -> String {
        if self.remote_path.is_empty() {
            self.backend_name.clone()
        } else {
            format!("{}:{}", self.backend_name, self.remote_path)
        }
    }
}

/// A live mount.
pub struct MountHandle {
    pub record: MountRecord,
    #[cfg(unix)]
    session: Option<fuser::BackgroundSession>,
}

impl std::fmt::Debug for MountHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MountHandle")
            .field("mountpoint", &self.record.mountpoint)
            .field("mounted", &self.is_mounted())
            .finish()
    }
}

impl MountHandle {
    pub fn is_mounted(&self) -> bool {
        self.record.mountpoint.is_dir()
    }

    /// Unmount and wait for the session to end.
    #[cfg(unix)]
    pub fn unmount(self) -> Result<()> {
        match self.session {
            Some(s) => s.umount_and_join().map_err(|e| {
                omni_core::Error::Other(format!(
                    "unmounting {}: {e}",
                    self.record.mountpoint.display()
                ))
            }),
            None => Ok(()),
        }
    }

    #[cfg(not(unix))]
    pub fn unmount(self) -> Result<()> {
        Err(omni_core::Error::unsupported(
            std::env::consts::OS,
            "mounting a filesystem",
        ))
    }
}

/// Owns every live mount.
#[derive(Default)]
pub struct MountManager {
    handles: parking_lot::Mutex<Vec<MountHandle>>,
    path: Option<PathBuf>,
}

impl std::fmt::Debug for MountManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MountManager")
            .field("mounted", &self.handles.lock().len())
            .finish()
    }
}

impl MountManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep the mount list on disk so it can be restored.
    pub fn with_store(path: impl Into<PathBuf>) -> Self {
        Self {
            handles: parking_lot::Mutex::new(Vec::new()),
            path: Some(path.into()),
        }
    }

    pub fn store_path(&self) -> PathBuf {
        self.path
            .clone()
            .unwrap_or_else(|| omni_core::paths::sub("mounts.json"))
    }

    pub fn records(&self) -> Vec<MountRecord> {
        let live = self.handles.lock();
        let mut all: Vec<MountRecord> = live.iter().map(|h| h.record.clone()).collect();
        // Keep records we know about but that are not live in this process, so a
        // second window does not forget a mount the daemon owns.
        for r in self.persisted() {
            if !all.iter().any(|l| l.id == r.id) {
                all.push(r);
            }
        }
        all
    }

    pub fn persisted(&self) -> Vec<MountRecord> {
        omni_core::store::read_or_default(&self.store_path())
    }

    fn save(&self) {
        let recs: Vec<MountRecord> = self.handles.lock().iter().map(|h| h.record.clone()).collect();
        let persisted: Vec<MountRecord> = self
            .persisted()
            .into_iter()
            .filter(|p| recs.iter().any(|r| r.id == p.id))
            .collect();
        let mut all = recs;
        all.extend(persisted);
        let _ = omni_core::store::write_json(&self.store_path(), &all);
    }

    /// Mount `vfs` at `mountpoint`.
    pub fn mount(
        &self,
        record: MountRecord,
        vfs: Arc<dyn Vfs>,
        allow_other: bool,
    ) -> Result<String> {
        std::fs::create_dir_all(&record.mountpoint)?;
        #[cfg(unix)]
        let id = record.id.clone();

        #[cfg(unix)]
        {
            let fs = crate::fuse::FuseFs::new(
                vfs,
                record.read_only,
                if record.cache_bytes > 0 {
                    record.cache_bytes
                } else {
                    256 * 1024 * 1024
                },
            );
            let cfg = crate::fuse::mount_options(
                &format!("OmniDrive-{}", record.backend_name),
                record.read_only,
                allow_other,
            );
            // fuser wants a &[MountOption]-style config; the options are already
            // validated by `mount_options`.
            let session = fuser::spawn_mount(fs, &record.mountpoint, &cfg).map_err(|e| {
                omni_core::Error::Other(format!(
                    "could not mount at {}: {e}",
                    record.mountpoint.display()
                ))
            })?;
            self.handles.lock().push(MountHandle {
                record,
                session: Some(session),
            });
            self.save();
            Ok(id)
        }
        #[cfg(not(unix))]
        {
            // Keeping the parameters named means the signature stays identical on
            // every platform, which the service layer relies on.
            let _ = (&record, vfs, allow_other, &self.handles);
            Err(omni_core::Error::unsupported(
                std::env::consts::OS,
                crate::winfsp::install_hint(),
            ))
        }
    }

    /// Unmount by id.
    pub fn unmount(&self, id: &str) -> Result<()> {
        let handle = {
            let mut live = self.handles.lock();
            match live.iter().position(|h| h.record.id == id) {
                Some(i) => live.remove(i),
                None => {
                    // Not live here: remove the persisted record anyway so it
                    // stops being offered at startup.
                    let mut all = self.persisted();
                    all.retain(|r| r.id != id);
                    let _ = omni_core::store::write_json(&self.store_path(), &all);
                    return Ok(());
                }
            }
        };
        let r = handle.unmount();
        self.save();
        r
    }

    pub fn unmount_all(&self) {
        let handles: Vec<MountHandle> = {
            let mut live = self.handles.lock();
            std::mem::take(&mut *live)
        };
        for h in handles {
            let _ = h.unmount();
        }
    }

    pub fn is_mounted(&self, id: &str) -> bool {
        self.handles
            .lock()
            .iter()
            .any(|h| h.record.id == id && h.is_mounted())
    }

    pub fn count(&self) -> usize {
        self.handles.lock().len()
    }

    /// Records that should be mounted again at startup.
    pub fn to_restore(&self) -> Vec<MountRecord> {
        self.persisted().into_iter().filter(|r| r.persist).collect()
    }
}

impl Drop for MountManager {
    fn drop(&mut self) {
        self.unmount_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, dir: &std::path::Path) -> MountRecord {
        MountRecord {
            id: id.into(),
            backend: "b1".into(),
            backend_name: "Drive".into(),
            remote_path: "photos".into(),
            mountpoint: dir.join("mnt"),
            read_only: false,
            cache_bytes: 0,
            persist: true,
            created_unix: 1,
            kind: None,
        }
    }

    #[test]
    fn records_persist_and_can_be_restored() {
        let d = std::env::temp_dir().join(format!("omni-mgr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("mounts.json");
        let m = MountManager::with_store(&path);
        omni_core::store::write_json(&path, &vec![rec("m1", &d)]).unwrap();
        let restore = m.to_restore();
        assert_eq!(restore.len(), 1);
        assert_eq!(restore[0].id, "m1");
        assert!(m.records().iter().any(|r| r.id == "m1"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn non_persistent_mounts_are_not_restored() {
        let d = std::env::temp_dir().join(format!("omni-mgr2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("mounts.json");
        let m = MountManager::with_store(&path);
        let mut r = rec("m1", &d);
        r.persist = false;
        omni_core::store::write_json(&path, &vec![r]).unwrap();
        assert!(m.to_restore().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn unmount_of_an_unknown_id_is_not_an_error() {
        let d = std::env::temp_dir().join(format!("omni-mgr3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let m = MountManager::with_store(d.join("mounts.json"));
        assert!(m.unmount("nope").is_ok());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn remote_display_includes_the_path() {
        let r = rec("m", std::path::Path::new("/tmp"));
        assert_eq!(r.display_remote(), "Drive:photos");
    }
}
