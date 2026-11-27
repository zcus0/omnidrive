//! Resolusi tool eksternal (rclone, smartctl).
//!
//! Urutan pencarian:
//! 1. environment override (`OMNIDRIVE_RCLONE` / `OMNIDRIVE_SMARTCTL`)
//! 2. binary yang **dibundel** di dalam aplikasi (`<exe dir>/tools/<tool>/…`)
//! 3. `PATH` sistem
//!
//! Dengan cara ini pengguna cukup memasang aplikasi sekali — rclone dan
//! smartctl sudah ikut di dalam installer, tidak perlu diinstal terpisah.

use std::path::{Path, PathBuf};

/// Environment variable untuk menunjuk binary secara manual.
pub fn env_override(tool: &str) -> Option<PathBuf> {
    let key = match tool {
        "rclone" => "OMNIDRIVE_RCLONE",
        "smartctl" => "OMNIDRIVE_SMARTCTL",
        _ => return None,
    };
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).map(PathBuf::from)
}

/// Folder name used inside `resources/tools/` for a given tool.
fn bundled_folder(tool: &str) -> &str {
    match tool {
        "smartctl" => "smartmontools",
        _ => tool,
    }
}

/// Folder kandidat tempat tool bisa dibundel.
fn candidate_dirs(tool: &str) -> Vec<PathBuf> {
    let folder = bundled_folder(tool);
    let mut out = Vec::new();

    // 0. resource directory yang dilaporkan oleh shell aplikasi (Tauri)
    if let Ok(dir) = std::env::var("OMNIDRIVE_RESOURCE_DIR") {
        let dir = PathBuf::from(dir);
        out.push(dir.join("tools").join(folder));
        out.push(dir.join("resources").join("tools").join(folder));
    }

    // 1. layouts that ship with an installed app
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join("tools").join(folder));
            out.push(dir.join("resources").join("tools").join(folder));
        }
    }

    // 2. layouts inside the source tree: walk up from the exe and from the
    //    working directory looking for the bundled resource folders
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push(dir.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    for root in roots {
        let mut cur = Some(root.as_path());
        for _ in 0..5 {
            let Some(dir) = cur else { break };
            out.push(dir.join("resources").join("tools").join(folder));
            out.push(dir.join("apps/desktop/src-tauri/resources/tools").join(folder));
            cur = dir.parent();
        }
    }

    out.dedup();
    out
}

/// Cari sebuah binary: override → bundel → PATH.
pub fn find(tool: &str, exe_names: &[&str]) -> Option<PathBuf> {
    if let Some(p) = env_override(tool) {
        if p.exists() {
            return Some(p);
        }
    }
    for dir in candidate_dirs(tool) {
        for name in exe_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    which(exe_names)
}

/// Cari executable di PATH.
fn which(exe_names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for name in exe_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Binary rclone (bundel atau sistem).
pub fn rclone_bin() -> Option<PathBuf> {
    find("rclone", &["rclone.exe", "rclone"])
}

/// Binary smartctl (bundel atau sistem).
pub fn smartctl_bin() -> Option<PathBuf> {
    find("smartctl", &["smartctl.exe", "smartctl"])
}

/// rclone siap pakai?
pub fn rclone_available() -> bool {
    rclone_bin().is_some()
}

/// smartctl siap pakai?
pub fn smartctl_available() -> bool {
    smartctl_bin().is_some()
}

/// Sumber tool untuk ditampilkan di UI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolSource {
    /// Dibundel di dalam aplikasi.
    Bundled,
    /// Terpasang di sistem (PATH).
    System,
}

impl ToolSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Bundled => "Terbundel di aplikasi",
            Self::System => "Terpasang di sistem",
        }
    }
}

/// Deskripsi tool untuk UI: path + asal + tersedia atau tidak.
pub fn describe(tool: &str, exe_names: &[&str]) -> (Option<PathBuf>, Option<ToolSource>) {
    if let Some(p) = env_override(tool) {
        if p.exists() {
            return (Some(p), Some(ToolSource::System));
        }
    }
    for dir in candidate_dirs(tool) {
        for name in exe_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return (Some(candidate), Some(ToolSource::Bundled));
            }
        }
    }
    match which(exe_names) {
        Some(p) => (Some(p), Some(ToolSource::System)),
        None => (None, None),
    }
}

pub fn describe_rclone() -> (Option<PathBuf>, Option<ToolSource>) {
    describe("rclone", &["rclone.exe", "rclone"])
}

pub fn describe_smartctl() -> (Option<PathBuf>, Option<ToolSource>) {
    describe("smartctl", &["smartctl.exe", "smartctl"])
}

/// Folder konfigurasi rclone milik aplikasi (remote terisolasi per pengguna).
pub fn rclone_config_path() -> PathBuf {
    crate::store::data_dir().join("rclone.conf")
}

/// Environment tambahan untuk menjalankan rclone (config terisolasi).
pub fn rclone_env() -> Vec<(String, String)> {
    vec![(
        "RCLONE_CONFIG".to_string(),
        rclone_config_path().to_string_lossy().to_string(),
    )]
}

/// Jalankan rclone dengan konfigurasi aplikasi.
pub fn rclone_command() -> Option<(PathBuf, Vec<(String, String)>)> {
    rclone_bin().map(|bin| (bin, rclone_env()))
}

/// whether a path points at an existing file
pub fn is_file(p: &Path) -> bool {
    p.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_reports_something_sane() {
        let (path, source) = describe_rclone();
        if let Some(p) = path {
            assert!(p.is_file());
            assert!(source.is_some());
        }
    }

    #[test]
    fn config_path_is_inside_data_dir() {
        let cfg = rclone_config_path();
        assert!(cfg.to_string_lossy().contains("omnidrive"));
        assert_eq!(cfg.parent(), Some(crate::store::data_dir().as_path()));
    }

    #[test]
    fn env_override_is_respected() {
        std::env::set_var("OMNIDRIVE_RCLONE", "C:/definitely/not/here/rclone.exe");
        let p = env_override("rclone");
        assert!(p.is_some());
        std::env::remove_var("OMNIDRIVE_RCLONE");
    }
}
