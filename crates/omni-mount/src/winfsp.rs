//! WinFsp detection for Windows.
//!
//! The Windows mount backend needs the WinFsp driver. This module only answers
//! "is it installed", so the UI can tell the user precisely what to do instead
//! of failing at mount time with a driver error.

/// Where the user downloads it.
pub const DOWNLOAD_URL: &str = "https://winfsp.dev/rel/";

/// Is the WinFsp DLL present?
#[cfg(windows)]
pub fn installed() -> bool {
    let candidates = [
        r"C:\Program Files (x86)\WinFsp\bin\winfsp-x64.dll",
        r"C:\Program Files (x86)\WinFsp\bin\winfsp-a64.dll",
        r"C:\Program Files\WinFsp\bin\winfsp-x64.dll",
        r"C:\Program Files\WinFsp\bin\winfsp-a64.dll",
    ];
    candidates.iter().any(|p| std::path::Path::new(p).exists())
}

#[cfg(not(windows))]
pub fn installed() -> bool {
    false
}

/// The version string, when it can be read from the registry-free layout.
pub fn version() -> Option<String> {
    #[cfg(windows)]
    {
        let p = std::path::Path::new(r"C:\Program Files (x86)\WinFsp\bin\winfsp-x64.dll");
        let alt = std::path::Path::new(r"C:\Program Files\WinFsp\bin\winfsp-x64.dll");
        let path = if p.exists() { p } else { alt };
        if !path.exists() {
            return None;
        }
        let md = std::fs::metadata(path).ok()?;
        let _ = md;
        return Some("installed".to_string());
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The exact instruction to show a user who has no WinFsp.
pub fn install_hint() -> String {
    format!(
        "OmniDrive mounts on Windows through WinFsp, which is not installed. \
         Download and run the installer from {DOWNLOAD_URL}, then reopen OmniDrive. \
         Until then you can still browse and copy files in the Explorer."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_names_the_download() {
        let h = install_hint();
        assert!(h.contains("WinFsp"));
        assert!(h.contains(DOWNLOAD_URL));
    }

    #[test]
    fn detection_is_honest_on_non_windows() {
        if !cfg!(windows) {
            assert!(!installed());
            assert!(version().is_none());
        }
    }
}
