//! Source registry: the list of places the Explorer can browse.
//!
//! A source is a local folder, a pool (merged view) or a cloud remote.
//! Sources are persisted in `~/.omnidrive/sources.json`.

use crate::store;
use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum SourceKind {
    /// A folder on this machine.
    Local,
    /// A pool (merged view across disks).
    Pool,
    /// A cloud remote (rclone).
    Remote,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    /// Local folder path, pool id or remote name depending on `kind`.
    pub target: String,
    pub pool_id: Option<String>,
    pub read_only: bool,
}

impl Source {
    pub fn local(name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        let name = name.into();
        let path: PathBuf = path.into();
        Self {
            id: format!("local-{}", crate::pool::Pool::new(name.clone()).id),
            name,
            kind: SourceKind::Local,
            target: path.to_string_lossy().to_string(),
            pool_id: None,
            read_only: false,
        }
    }

    pub fn pool(id: &str, name: &str, pool_id: &str) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            kind: SourceKind::Pool,
            target: pool_id.to_string(),
            pool_id: Some(pool_id.to_string()),
            read_only: false,
        }
    }

    pub fn remote(name: &str, remote: &str) -> Self {
        Self {
            id: format!("remote-{remote}"),
            name: name.to_string(),
            kind: SourceKind::Remote,
            target: remote.to_string(),
            pool_id: None,
            read_only: false,
        }
    }
}

/// CRUD for the source list.
#[derive(Debug, Clone)]
pub struct SourceStore {
    path: PathBuf,
}

impl Default for SourceStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SourceStore {
    pub fn new() -> Self {
        Self {
            path: store::data_dir().join("sources.json"),
        }
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn list(&self) -> Vec<Source> {
        store::read_json::<Vec<Source>>(&self.path).unwrap_or_default()
    }

    pub fn save(&self, sources: &[Source]) -> Result<()> {
        store::write_json(&self.path, &sources)
    }

    pub fn upsert(&self, source: &Source) -> Result<()> {
        let mut list = self.list();
        match list.iter_mut().find(|s| s.id == source.id) {
            Some(slot) => *slot = source.clone(),
            None => list.push(source.clone()),
        }
        self.save(&list)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let mut list = self.list();
        list.retain(|s| s.id != id);
        self.save(&list)
    }
}

/// Local drives discovered on this machine (Windows: drive letters).
pub fn discover_local_drives() -> Vec<Source> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        for letter in crate::drive::system_letters() {
            let root = format!("{letter}:\\");
            let label = windows_volume_label(&root).unwrap_or_else(|| format!("Drive {letter}"));
            let mut s = Source::local(label, &root);
            s.id = format!("local-drive-{letter}");
            out.push(s);
        }
    }
    #[cfg(not(windows))]
    {
        for (name, path) in [("Root", "/"), ("Home", &home_dir())] {
            let mut s = Source::local(name, path);
            s.id = format!("local-{}-{}", name.to_lowercase(), path.replace('/', "_"));
            out.push(s);
        }
    }
    out
}

#[cfg(not(windows))]
fn home_dir() -> String {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| "/".into())
}

#[cfg(windows)]
fn windows_volume_label(root: &str) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetVolumeInformationW(
            lprootpathname: *const u16,
            lpvolumenamebuffer: *mut u16,
            nvolumenamebuffersize: u32,
            lpvolumeserialnumber: *mut u32,
            lpmaximumcomponentlength: *mut u32,
            lpfilesystemflags: *mut u32,
            lpfilesystemnamebuffer: *mut u16,
            nfilesystemnamebuffersize: u32,
        ) -> i32;
    }
    let wide: Vec<u16> = std::ffi::OsStr::new(root)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut buf = vec![0u16; 256];
    // SAFETY: wide is NUL terminated, buf is a valid 256 wide buffer.
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Cloud remotes known to rclone (empty when rclone is not available).
pub fn discover_rclone_remotes() -> Vec<Source> {
    let Some((bin, env)) = crate::tools::rclone_command() else {
        return Vec::new();
    };
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("listremotes");
    for (k, v) in env {
        cmd.env(k, v);
    }
    match cmd.output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter(|l| l.ends_with(':'))
            .map(|l| {
                let name = l.trim_end_matches(':').to_string();
                let label = name
                    .split(':')
                    .next()
                    .unwrap_or(&name)
                    .to_uppercase();
                Source::remote(label.as_str(), name.as_str())
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Is rclone installed and runnable (bundled or system)?
pub fn rclone_available() -> bool {
    crate::tools::rclone_available()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_store_roundtrip() {
        let p = std::env::temp_dir().join(format!("omni-src-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        let store = SourceStore::at(p.join("sources.json"));
        let s = Source::local("Docs", p.join("docs"));
        store.upsert(&s).unwrap();
        assert_eq!(store.list().len(), 1);
        store.remove(&s.id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn local_source_holds_path() {
        let s = Source::local("Data", "D:/Data");
        assert_eq!(s.kind, SourceKind::Local);
        assert_eq!(s.target, "D:/Data");
    }
}
