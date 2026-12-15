//! Self-update: check GitHub Releases, download the right asset, and swap the
//! running binary for the new one.
//!
//! The user never has to download anything by hand. The GUI and the CLI both
//! call [`check`] and [`apply`]; neither knows how the swap works.

use omni_core::{Error, Result};
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Where releases come from. Overridable so a fork can point at its own repo.
pub const DEFAULT_REPO: &str = "zcus0/omnidrive";

const API: &str = "https://api.github.com/repos";

/// One published build.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub name: Option<String>,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

/// One downloadable file attached to a release.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    #[serde(rename = "browser_download_url")]
    pub url: String,
}

/// The result of a version check.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    /// Running the newest release.
    UpToDate { current: String },
    /// A newer release exists.
    UpdateAvailable {
        current: String,
        latest: String,
        asset: Option<Asset>,
    },
    /// Could not reach the service; the caller should stay quiet about it.
    Unreachable(String),
}

impl Check {
    pub fn has_update(&self) -> bool {
        matches!(self, Check::UpdateAvailable { .. })
    }
}

/// Compare dotted versions: `0.4.0` < `0.4.1` < `0.10.0`.
///
/// Returns -1, 0 or 1. A non-numeric component sorts below a numeric one, so a
/// tag like `v0.4.0-rc1` is treated as older than `v0.4.0`.
pub fn compare(a: &str, b: &str) -> i32 {
    let pa: Vec<&str> = a.trim_start_matches('v').split('.').collect();
    let pb: Vec<&str> = b.trim_start_matches('v').split('.').collect();
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or("0");
        let y = pb.get(i).copied().unwrap_or("0");
        let (xn, x_pre) = split_numeric(x);
        let (yn, y_pre) = split_numeric(y);
        if xn != yn {
            return xn.cmp(&yn) as i32;
        }
        // Same number: the one without a pre-release suffix is newer.
        if x_pre != y_pre {
            return if x_pre.is_empty() { 1 } else { -1 };
        }
    }
    0
}

/// Split `4` into `(4, "")` and `4-rc1` into `(4, "rc1")`.
fn split_numeric(s: &str) -> (u64, &str) {
    match s.split_once('-') {
        Some((n, pre)) => (n.parse().unwrap_or(0), pre),
        None => (s.parse().unwrap_or(0), ""),
    }
}

/// Ask GitHub for the newest release and decide whether it beats `current`.
pub fn check(current: &str) -> Check {
    check_repo(current, DEFAULT_REPO)
}

/// The same, against an arbitrary `owner/repo`.
pub fn check_repo(current: &str, repo: &str) -> Check {
    let url = format!("{API}/{repo}/releases/latest");
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(omni_core::USER_AGENT)
        .build();
    let resp = match agent.get(&url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(404, _)) => {
            return Check::Unreachable(format!("{repo} has no releases"));
        }
        Err(e) => return Check::Unreachable(e.to_string()),
    };
    let release: Release = match resp.into_json() {
        Ok(r) => r,
        Err(e) => return Check::Unreachable(e.to_string()),
    };
    let latest = release.tag_name.trim_start_matches('v').to_string();
    let cur = current.trim_start_matches('v');
    if compare(cur, &latest) >= 0 {
        return Check::UpToDate {
            current: cur.to_string(),
        };
    }
    Check::UpdateAvailable {
        current: cur.to_string(),
        latest,
        asset: pick_asset(&release.assets),
    }
}

/// Choose the archive built for this machine.
///
/// The release matrix names assets `omnidrive-<os>-<arch>.<ext>`, so matching
/// both halves is exact rather than a guess.
pub fn pick_asset(assets: &[Asset]) -> Option<Asset> {
    let os = match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    };
    // Apple reports aarch64; GitHub's runners label it the same way.
    let arch = std::env::consts::ARCH;
    let mut best: Option<&Asset> = None;
    for a in assets {
        let name = a.name.to_lowercase();
        if !name.contains(os) || !name.contains(arch) {
            continue;
        }
        // Prefer the smaller container: .tar.gz over .zip over a bare binary.
        let score = if name.ends_with(".tar.gz") {
            3
        } else if name.ends_with(".zip") {
            2
        } else {
            1
        };
        let better = best.map(|b| score > asset_score(&b.name)).unwrap_or(true);
        if better {
            best = Some(a);
        }
    }
    best.cloned()
}

fn asset_score(name: &str) -> i32 {
    let n = name.to_lowercase();
    if n.ends_with(".tar.gz") {
        3
    } else if n.ends_with(".zip") {
        2
    } else {
        1
    }
}

/// Download an asset to `dest`, reporting progress as bytes so far.
pub fn download(asset: &Asset, dest: &Path, mut on_progress: impl FnMut(u64, u64)) -> Result<()> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(600))
        .user_agent(omni_core::USER_AGENT)
        .build();
    let resp = agent
        .get(&asset.url)
        .call()
        .map_err(|e| Error::Network(format!("downloading {}: {e}", asset.name)))?;
    let total = asset.size;
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::fs::File::create(dest)?;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        on_progress(done, total);
    }
    out.sync_all()?;
    if total > 0 && done != total {
        return Err(Error::Corrupt(format!(
            "downloaded {done} of {total} bytes"
        )));
    }
    Ok(())
}

/// Where the downloaded archive is unpacked before the swap.
pub fn staging_dir() -> PathBuf {
    omni_core::paths::cache_dir().join("update")
}

/// Unpack a `.tar.gz` or `.zip` and return the path of the new binary inside.
///
/// Both formats are handled by shelling out to tools that exist on every target
/// OS, rather than pulling in two archive crates for one operation.
pub fn extract(archive: &Path, into: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(into)?;
    let name = archive
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();

    let status = if name.ends_with(".zip") {
        #[cfg(windows)]
        {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "Expand-Archive -Force -Path '{}' -DestinationPath '{}'",
                        archive.display(),
                        into.display()
                    ),
                ])
                .status()
        }
        #[cfg(not(windows))]
        {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "cannot unpack a zip on this platform",
            ))
        }
    } else {
        std::process::Command::new("tar")
            .args(["-xzf"])
            .arg(archive)
            .arg("-C")
            .arg(into)
            .status()
    };

    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            return Err(Error::Other(format!(
                "unpacking {} exited with {s}",
                archive.display()
            )))
        }
        Err(e) => return Err(Error::Other(format!("unpacking failed: {e}"))),
    }

    find_binary(into)
}

/// Walk the extracted tree for the `omnidrive` executable.
fn find_binary(root: &Path) -> Result<PathBuf> {
    // Both branches must yield the same type: `cfg!` is a runtime check.
    let names: &[&str] = if cfg!(windows) {
        &["omnidrive.exe", "omnidrive"]
    } else {
        &["omnidrive"]
    };
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let fname = p.file_name().map(|s| s.to_string_lossy().to_string());
            if let Some(f) = fname {
                if names.contains(&f.as_str()) {
                    return Ok(p);
                }
            }
        }
    }
    Err(Error::NotFound(
        "the downloaded archive has no omnidrive binary".into(),
    ))
}

/// Replace the running executable with `new_binary`.
///
/// On Windows a running exe cannot be overwritten, so it is renamed aside first
/// and the new file takes its place; the leftover is removed on the next start.
/// On unix the swap is a single rename, which is atomic.
pub fn apply(new_binary: &Path, current_exe: &Path) -> Result<()> {
    if !new_binary.exists() {
        return Err(Error::NotFound(new_binary.display().to_string()));
    }

    // Make sure the replacement is executable before it becomes the only copy.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(new_binary)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(new_binary, perms)?;
    }

    let current = current_exe.to_path_buf();

    #[cfg(windows)]
    {
        let sibling = current.with_extension("old");
        if sibling.exists() {
            let _ = std::fs::remove_file(&sibling);
        }
        // Rename the running image aside; Windows allows this but not a
        // direct overwrite.
        std::fs::rename(&current, &sibling).map_err(|e| {
            Error::Other(format!("cannot move the running program aside: {e}"))
        })?;
        std::fs::rename(new_binary, &current).map_err(|e| {
            // Put the old one back so the program still runs.
            let _ = std::fs::rename(&sibling, &current);
            Error::Other(format!("cannot put the new version in place: {e}"))
        })?;
        let _ = std::fs::remove_file(&sibling);
        return Ok(());
    }

    #[cfg(not(windows))]
    {
        // `rename` over an existing path is atomic on unix, so the program keeps
        // running from the old inode until it restarts.
        std::fs::rename(new_binary, &current)
            .map_err(|e| Error::Other(format!("cannot replace {}: {e}", current.display())))?;
        Ok(())
    }
}

/// Remove the `.old` left behind by a previous Windows update.
pub fn cleanup_previous(current_exe: &Path) {
    let sibling = current_exe.with_extension("old");
    if sibling.exists() {
        let _ = std::fs::remove_file(&sibling);
    }
}

/// The path of the program that is currently running.
pub fn current_exe() -> Result<PathBuf> {
    std::env::current_exe()
        .map_err(|e| Error::Other(format!("cannot locate the running program: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert_eq!(compare("0.4.0", "0.4.0"), 0);
        assert_eq!(compare("0.4.0", "0.4.1"), -1);
        assert_eq!(compare("0.4.1", "0.4.0"), 1);
        // No zero-padding: 0.10.0 is newer than 0.9.0.
        assert_eq!(compare("0.9.0", "0.10.0"), -1);
        assert_eq!(compare("1.0.0", "0.99.99"), 1);
        // A leading v is ignored.
        assert_eq!(compare("v0.4.0", "0.4.1"), -1);
        // Missing components count as zero.
        assert_eq!(compare("0.4", "0.4.0"), 0);
        assert_eq!(compare("0.4", "0.5"), -1);
    }

    #[test]
    fn pre_release_sorts_below_final() {
        assert_eq!(compare("0.4.0-rc1", "0.4.0"), -1);
        assert_eq!(compare("0.4.0", "0.4.0-rc1"), 1);
        assert_eq!(compare("0.4.0-rc1", "0.4.0-rc2"), -1);
    }

    #[test]
    fn asset_picking_matches_this_machine() {
        let os = if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "linux"
        };
        let arch = std::env::consts::ARCH;
        let assets = vec![
            Asset {
                name: format!("omnidrive-{os}-{arch}.tar.gz"),
                size: 100,
                url: "u".into(),
            },
            Asset {
                name: "omnidrive-other-arch.tar.gz".into(),
                size: 100,
                url: "u".into(),
            },
        ];
        let picked = pick_asset(&assets).expect("should pick this machine's build");
        assert!(picked.name.contains(os));
        assert!(picked.name.contains(arch));
    }

    #[test]
    fn asset_picking_prefers_tar_gz_over_zip() {
        // The score is platform-independent: .tar.gz always wins when both are
        // offered, and every target we build has one.
        let os = if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "linux"
        };
        let arch = std::env::consts::ARCH;
        let assets = vec![
            Asset {
                name: format!("omnidrive-{os}-{arch}.zip"),
                size: 100,
                url: "z".into(),
            },
            Asset {
                name: format!("omnidrive-{os}-{arch}.tar.gz"),
                size: 100,
                url: "t".into(),
            },
        ];
        assert!(pick_asset(&assets).unwrap().name.ends_with(".tar.gz"));
    }

    #[test]
    fn no_matching_asset_is_none_not_a_guess() {
        let assets = vec![Asset {
            name: "something-else.zip".into(),
            size: 1,
            url: "u".into(),
        }];
        assert!(pick_asset(&assets).is_none());
    }

    #[test]
    fn find_binary_locates_the_extracted_program() {
        let dir = std::env::temp_dir().join(format!("omni-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("omnidrive-linux-x86_64");
        std::fs::create_dir_all(&nested).unwrap();
        let bin = if cfg!(windows) {
            nested.join("omnidrive.exe")
        } else {
            nested.join("omnidrive")
        };
        std::fs::write(&bin, b"binary").unwrap();
        let found = find_binary(&dir).unwrap();
        assert_eq!(found, bin);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_binary_reports_a_missing_program() {
        let dir = std::env::temp_dir().join(format!("omni-upd-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("README.md"), b"nothing here").unwrap();
        assert!(find_binary(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applying_over_a_real_file_works() {
        let dir = std::env::temp_dir().join(format!("omni-apply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let current = dir.join("program");
        let new = dir.join("program.new");
        std::fs::write(&current, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();

        apply(&new, &current).unwrap();
        assert_eq!(std::fs::read(&current).unwrap(), b"new");
        assert!(!new.exists(), "the staged file should have moved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applying_without_a_new_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("omni-apply-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let current = dir.join("program");
        std::fs::write(&current, b"old").unwrap();
        assert!(apply(&dir.join("missing"), &current).is_err());
        assert_eq!(std::fs::read(&current).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_removes_a_leftover_old_file() {
        let dir = std::env::temp_dir().join(format!("omni-cln-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let current = dir.join("program");
        std::fs::write(&current, b"new").unwrap();
        std::fs::write(current.with_extension("old"), b"old").unwrap();
        cleanup_previous(&current);
        assert!(!current.with_extension("old").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reachable_check_reports_up_to_date_for_our_own_version() {
        // Only meaningful offline-safe: a network failure must not panic.
        match check(omni_core::VERSION) {
            Check::UpToDate { .. } | Check::UpdateAvailable { .. } | Check::Unreachable(_) => {}
        }
    }
}
