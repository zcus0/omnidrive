//! WinFsp runtime management (Windows only).
//!
//! A real merged filesystem on Windows needs the WinFsp driver. It is a
//! kernel driver, so installing it needs one UAC elevation — the app itself
//! stays a per-user install. After WinFsp is there, `rclone mount` exposes the
//! pool as a real drive letter.

use crate::{OmniError, Result};
use std::path::PathBuf;

const WINFSP_URL: &str =
    "https://github.com/winfsp/winfsp/releases/download/v2.2/winfsp-2.2.26323.msi";

/// Is WinFsp installed on this machine?
pub fn installed() -> bool {
    #[cfg(windows)]
    {
        // WinFsp installs all bitnesses under "<ProgramFiles(x86)>\WinFsp\bin"
        // (and "<ProgramFiles>\WinFsp\bin" on some installs) — look for the
        // 64-bit runtime, that is the one rclone loads.
        let mut dirs: Vec<PathBuf> = Vec::new();
        for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            if let Ok(p) = std::env::var(var) {
                dirs.push(PathBuf::from(p).join("WinFsp").join("bin"));
            }
        }
        dirs.iter().any(|dir| {
            dir.join("winfsp-x64.dll").is_file() || dir.join("winfsp-a64.dll").is_file()
        })
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Where the downloaded installer is kept.
pub fn installer_path() -> PathBuf {
    crate::store::data_dir().join("cache").join("winfsp.msi")
}

/// Install WinFsp (downloads the MSI if needed, then elevates one time).
pub fn install() -> Result<()> {
    #[cfg(not(windows))]
    {
        Err(OmniError::External(
            "WinFsp hanya untuk Windows — di Linux pakai FUSE (sudah ada di distro)".into(),
        ))
    }
    #[cfg(windows)]
    {
        let msi = installer_path();
        if !msi.exists() {
            if let Some(parent) = msi.parent() {
                std::fs::create_dir_all(parent)?;
            }
            download(WINFSP_URL, &msi)?;
        }
        // elevated silent install: one UAC prompt, then the driver is in place
        let status = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "Start-Process msiexec -Verb RunAs -Wait -ArgumentList '/i','{}','/qn'",
                    msi.display()
                ),
            ])
            .status()
            .map_err(|e| OmniError::External(format!("gagal menjalankan msiexec: {e}")))?;
        if !status.success() {
            return Err(OmniError::External(
                "instalasi WinFsp dibatalkan atau gagal (perlu persetujuan admin)".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
fn download(url: &str, dest: &PathBuf) -> Result<()> {
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing",
                url,
                dest.display()
            ),
        ])
        .output()
        .map_err(|e| OmniError::External(format!("gagal mengunduh: {e}")))?;
    if !out.status.success() {
        return Err(OmniError::External(format!(
            "gagal mengunduh WinFsp: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}
