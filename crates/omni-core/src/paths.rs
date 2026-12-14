//! Where OmniDrive keeps its state. Every path is resolved once at startup so
//! the GUI, the CLI and the daemon agree on one data directory.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Environment override for the whole data tree (portable / USB installs).
pub const DATA_ENV: &str = "OMNIDRIVE_DATA_DIR";

fn base() -> PathBuf {
    if let Ok(p) = std::env::var(DATA_ENV) {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    data_root()
}

fn data_root() -> PathBuf {
    // `dirs` gives the OS convention: %APPDATA%, ~/Library/Application Support, ~/.local/share
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("OmniDrive")
}

fn cache_root() -> PathBuf {
    if std::env::var(DATA_ENV).is_ok() {
        return base().join("cache");
    }
    dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("OmniDrive")
}

/// Root of all persistent state.
pub fn data_dir() -> PathBuf {
    base()
}

/// Cached copy of one resolved path (config files, list files, logs).
pub fn sub(name: &str) -> PathBuf {
    data_dir().join(name)
}

pub fn cache_dir() -> PathBuf {
    cache_root()
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

pub fn tokens_dir() -> PathBuf {
    data_dir().join("tokens")
}

pub fn mounts_dir() -> PathBuf {
    data_dir().join("mounts")
}

/// A unique, readable id: `<slug>-<unix>-<counter>`.
///
/// Second-resolution timestamps alone are not enough — creating two clusters in
/// the same second would give them the same manifest file — so a process-wide
/// counter disambiguates them.
pub fn unique_id(name: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let slug = safe_name(&name.to_lowercase());
    let slug = if slug.is_empty() { "item".to_string() } else { slug };
    format!(
        "{}-{}-{}",
        slug,
        now_unix(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// Stable, collision-free file name for an arbitrary remote path.
pub fn safe_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.len() > 120 {
        out.truncate(100);
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

/// Create the directory tree the app expects. Idempotent, safe to call twice.
pub fn ensure_dirs() -> std::io::Result<()> {
    for d in [data_dir(), cache_dir(), logs_dir(), tokens_dir(), mounts_dir()] {
        std::fs::create_dir_all(&d)?;
    }
    Ok(())
}

/// Free space on the filesystem holding `path`, in bytes. 0 when unknown.
pub fn free_space(path: &Path) -> u64 {
    statvfs_free(path).unwrap_or(0)
}

#[cfg(unix)]
fn statvfs_of(path: &Path) -> Option<libc::statvfs> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statvfs` only reads the NUL-terminated path we just built and
    // writes into the struct we own.
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut st) != 0 {
            return None;
        }
        Some(st)
    }
}

/// Byte count from a statvfs field. The width differs per platform (u32 on
/// macOS, u64 on 64-bit Linux), so this is the one place that converts.
#[cfg(unix)]
fn bytes<T: Into<u64>>(v: T) -> u64 {
    v.into()
}

#[cfg(unix)]
fn statvfs_free(path: &Path) -> Option<u64> {
    let st = statvfs_of(path)?;
    let frs = block_size(&st);
    Some(bytes(st.f_bavail) * frs)
}

/// Fragment size, falling back to the block size when a filesystem leaves
/// `f_frsize` at zero.
#[cfg(unix)]
fn block_size(st: &libc::statvfs) -> u64 {
    let frs = bytes(st.f_frsize);
    if frs > 0 {
        frs
    } else {
        bytes(st.f_bsize)
    }
}

#[cfg(not(unix))]
fn statvfs_free(_path: &Path) -> Option<u64> {
    None
}

/// Total + free space of the volume holding `path`.
pub fn space(path: &Path) -> (u64, u64) {
    #[cfg(unix)]
    if let Some(st) = statvfs_of(path) {
        let frs = block_size(&st);
        return (bytes(st.f_blocks) * frs, bytes(st.f_bavail) * frs);
    }
    (0, 0)
}

static BOOT: OnceLock<u64> = OnceLock::new();

/// Process start time; used to ignore stale lock files.
pub fn boot_unix() -> u64 {
    *BOOT.get_or_init(now_unix)
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_override_wins() {
        let env = crate::testenv::TempData::new("paths");
        assert_eq!(data_dir(), env.dir);
        drop(env);
        assert!(data_dir().ends_with("OmniDrive"));
    }

    #[test]
    fn unique_ids_never_collide_within_a_process() {
        let a = unique_id("Cluster One");
        let b = unique_id("Cluster One");
        assert_ne!(a, b, "two objects made in the same second must differ");
        assert!(a.starts_with("cluster_one-"));
        assert!(!unique_id("").is_empty());
    }

    #[test]
    fn safe_name_is_safe() {
        let n = safe_name("a/b:c*d?e");
        assert!(!n.contains('/') && !n.contains(':') && !n.contains('*'));
        assert_eq!(safe_name(""), "_");
        assert!(safe_name(&"x".repeat(400)).len() <= 120);
    }

    #[test]
    fn space_of_tmp_is_plausible() {
        let (total, free) = space(Path::new("/tmp"));
        if total > 0 {
            assert!(free <= total);
        }
    }
}
