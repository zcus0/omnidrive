//! Tiny persistence layer: app data directory + atomic JSON files.
//!
//! Everything the desktop app configures lives under `~/.omnidrive` so the
//! app is fully self-contained (no registry writes, no 3rd party install).

use crate::Result;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Root of all OmniDrive state: `~/.omnidrive`.
pub fn data_dir() -> PathBuf {
    crate::license::default_data_dir()
}

/// Sub-directory of the data dir, created on demand.
pub fn data_subdir(name: &str) -> Result<PathBuf> {
    let p = data_dir().join(name);
    std::fs::create_dir_all(&p)?;
    Ok(p)
}

/// Read a JSON file, returning `None` when missing or corrupt.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Write JSON atomically: temp file first, then rename over the target.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let data = serde_json::to_vec_pretty(value)?;
    std::fs::write(&tmp, data)?;
    // Windows rename() fails if the destination exists -> remove first.
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Append one line to a log-style text file (best effort).
pub fn append_line(path: &Path, line: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{line}")?;
    Ok(())
}

/// Read a text file, `None` when missing.
pub fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("omni-store-{}-{name}", std::process::id()))
    }

    #[test]
    fn json_roundtrip_and_atomic_write() {
        let p = tmp("json").join("state.json");
        let _ = std::fs::remove_file(&p);
        write_json(&p, &serde_json::json!({"a": 1})).unwrap();
        let back: serde_json::Value = read_json(&p).unwrap();
        assert_eq!(back["a"], 1);
        write_json(&p, &serde_json::json!({"a": 2})).unwrap();
        let back: serde_json::Value = read_json(&p).unwrap();
        assert_eq!(back["a"], 2);
        let _ = std::fs::remove_dir_all(tmp("json"));
    }

    #[test]
    fn corrupt_json_is_none() {
        let p = tmp("bad").join("state.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "not json").unwrap();
        let v: Option<serde_json::Value> = read_json(&p);
        assert!(v.is_none());
        let _ = std::fs::remove_dir_all(tmp("bad"));
    }
}
