//! `omni-mount` — the Air Live Drive equivalent.
//!
//! Any [`omni_vfs::Vfs`] can be mounted as a real filesystem: FUSE on Linux and
//! macOS, WinFsp on Windows. A file in a cloud folder then opens in any program,
//! and saving it writes straight back.

pub mod cache;
pub mod fuse;
pub mod manager;
pub mod winfsp;

pub use cache::ChunkCache;
pub use manager::{MountHandle, MountManager, MountRecord};

/// Whether this machine can mount a filesystem at all, and why not.
#[derive(Debug, Clone, PartialEq)]
pub struct Availability {
    pub available: bool,
    /// What is missing, phrased as an action the user can take.
    pub detail: String,
}

impl Availability {
    pub fn unavailable(why: impl Into<String>) -> Self {
        Self {
            available: false,
            detail: why.into(),
        }
    }
    pub fn ready(what: impl Into<String>) -> Self {
        Self {
            available: true,
            detail: what.into(),
        }
    }
}

/// Detect the platform's mount capability without trying to mount.
pub fn availability() -> Availability {
    #[cfg(target_os = "linux")]
    {
        if !std::path::Path::new("/dev/fuse").exists() {
            return Availability::unavailable(
                "/dev/fuse is missing. Load the fuse module: sudo modprobe fuse",
            );
        }
        if which("fusermount3").is_none() && which("fusermount").is_none() {
            return Availability::unavailable(
                "fusermount is missing. Install it: sudo apt install fuse3",
            );
        }
        Availability::ready("FUSE is available")
    }
    #[cfg(windows)]
    {
        if winfsp::installed() {
            Availability::ready("WinFsp is installed")
        } else {
            Availability::unavailable(format!(
                "WinFsp is not installed. Download it from {}",
                winfsp::DOWNLOAD_URL
            ))
        }
    }
    #[cfg(target_os = "macos")]
    {
        if std::path::Path::new("/usr/local/lib/libfuse.dylib").exists()
            || std::path::Path::new("/Library/Filesystems/macfuse.fs").exists()
        {
            Availability::ready("macFUSE is available")
        } else {
            Availability::unavailable(
                "macFUSE is not installed. Download it from https://macfuse.github.io",
            )
        }
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        Availability::unavailable("this operating system has no mount backend")
    }
}

/// Find an executable on PATH. Only the Linux probe needs this.
#[cfg(target_os = "linux")]
fn which(bin: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|p| p.join(bin))
        .find(|p| p.is_file())
}

/// A manager whose records live at an explicit path. Used by tests and by the
/// service so a second instance never clobbers the real mount list.
pub fn mount_manager_for_test(path: impl Into<std::path::PathBuf>) -> MountManager {
    MountManager::with_store(path)
}

/// Pick a mount point that is free, under `base`.
pub fn free_mount_point(base: &std::path::Path, name: &str) -> std::path::PathBuf {
    let clean = omni_core::paths::safe_name(name);
    let first = base.join(&clean);
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let candidate = base.join(format!("{clean}-{n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    base.join(format!("{clean}-{}", omni_core::paths::now_unix()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_is_answered_not_guessed() {
        let a = availability();
        // Both outcomes are legitimate; the point is that it never panics and
        // always explains itself.
        assert!(!a.detail.is_empty());
    }

    #[test]
    fn mount_points_do_not_collide() {
        let d = std::env::temp_dir().join(format!("omni-mp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let a = free_mount_point(&d, "cloud");
        assert!(a.ends_with("cloud"));
        std::fs::create_dir_all(&a).unwrap();
        let b = free_mount_point(&d, "cloud");
        assert_ne!(a, b);
        assert!(b.ends_with("cloud-2"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn mount_point_names_are_safe() {
        let d = std::env::temp_dir().join(format!("omni-mp2-{}", std::process::id()));
        let p = free_mount_point(&d, "my/drive: x");
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(!name.contains('/') && !name.contains(':'));
    }
}
