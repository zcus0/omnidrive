//! Filesystem capacity helpers + human readable sizes.
//!
//! Windows: `GetDiskFreeSpaceExW` through kernel32 (no extra crate needed).
//! Unix: `df -Pk` parsing (portable across Linux/macOS/BSD).

use std::path::Path;

/// (total_bytes, free_bytes) of the filesystem that holds `path`.
/// Falls back to the parent directory when `path` does not exist yet.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    if path.exists() {
        space_of(path)
    } else {
        path.parent().and_then(space_of)
    }
}

/// Total/free bytes of the filesystem that holds `path` (0,0 when unknown).
pub fn space_or_zero(path: &Path) -> (u64, u64) {
    space(path).unwrap_or((0, 0))
}

#[cfg(windows)]
fn space_of(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: wide is NUL-terminated; the out-params are valid locals.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free as *mut u64,
            &mut total as *mut u64,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        None
    } else {
        Some((total, free))
    }
}

#[cfg(unix)]
fn space_of(path: &Path) -> Option<(u64, u64)> {
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(path)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().rev().find(|l| l.trim().split_whitespace().count() >= 4)?;
    let f: Vec<&str> = line.split_whitespace().collect();
    // Filesystem 1024-blocks Used Available Capacity Mounted-on
    let total_kb: u64 = f.get(1)?.parse().ok()?;
    let avail_kb: u64 = f.get(3)?.parse().ok()?;
    Some((total_kb.saturating_mul(1024), avail_kb.saturating_mul(1024)))
}

/// Sum of all file sizes below `root` (used bytes of a folder).
pub fn dir_size(root: &Path) -> u64 {
    crate::walk_files(root)
        .iter()
        .filter_map(|p| p.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// Copy a file and keep its timestamps: a pooled file must stay as old as the
/// original, otherwise every move resets its age and age based rules
/// ("older than N days") never fire.
pub fn copy_preserving_mtime(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::copy(src, dst)?;
    preserve_times(src, dst)
}

/// Move a file and keep its timestamps. Rename first (same volume, keeps
/// everything), fall back to copy + delete across volumes.
pub fn move_preserving_mtime(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)?;
    preserve_times(src, dst)?;
    std::fs::remove_file(src)?;
    Ok(())
}

/// Copy the access/modification times of `src` onto `dst`.
pub fn preserve_times(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::metadata(src)?;
    let mut times = std::fs::FileTimes::new();
    if let Ok(a) = meta.accessed() {
        times = times.set_accessed(a);
    }
    if let Ok(m) = meta.modified() {
        times = times.set_modified(m);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(dst)?
        .set_times(times)
}

/// "1.4 GB" style formatting (binary units, one decimal).
pub fn human(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// Percentage helper that never divides by zero.
pub fn pct(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64 * 100.0).clamp(0.0, 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_formats() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(1023), "1023 B");
        assert_eq!(human(1024), "1.0 KB");
        assert_eq!(human(1536 * 1024), "1.5 MB");
    }

    #[test]
    fn pct_is_safe() {
        assert_eq!(pct(5, 0), 0.0);
        assert_eq!(pct(50, 100), 50.0);
    }

    #[test]
    fn space_of_existing_dir_is_plausible() {
        let d = std::env::temp_dir();
        let (total, free) = space(&d).expect("space for temp dir");
        assert!(total > 0);
        assert!(free <= total);
    }
}
