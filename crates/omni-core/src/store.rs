//! Atomic JSON persistence. Every write goes to a temp file in the same
//! directory and is renamed into place, so a crash or power cut leaves either
//! the old file or the new one — never a truncated one.

use crate::error::Result;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Read a JSON file. A missing file yields `Ok(None)`; a corrupt one is an
/// error so the caller can surface it instead of silently starting empty.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Read a JSON file, falling back to `T::default()` for a missing/blank file.
pub fn read_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    read_json(path).ok().flatten().unwrap_or_default()
}

/// Write a JSON file atomically, creating parents as needed.
pub fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_atomic(path, &bytes)
}

/// Write raw bytes atomically.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = temp_sibling(path);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    // Windows rename fails if the destination exists, so drop it first.
    if cfg!(windows) && path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}

/// Move `path` aside to `<name>.bak`. Used before destructive loads.
pub fn backup(path: &Path) -> Result<()> {
    if path.exists() {
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak");
        let bak = PathBuf::from(bak);
        if cfg!(windows) && bak.exists() {
            let _ = std::fs::remove_file(&bak);
        }
        std::fs::rename(path, bak)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Serialize, Deserialize, Default)]
    struct T {
        a: u32,
        b: String,
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-store-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn roundtrip_and_atomic_overwrite() {
        let d = dir("rt");
        let p = d.join("nested/x.json");
        assert_eq!(read_json::<T>(&p).unwrap(), None);
        write_json(&p, &T { a: 1, b: "hi".into() }).unwrap();
        assert_eq!(read_json::<T>(&p).unwrap(), Some(T { a: 1, b: "hi".into() }));
        write_json(&p, &T { a: 2, b: "yo".into() }).unwrap();
        assert_eq!(read_json::<T>(&p).unwrap().unwrap().a, 2);
        // no temp files left behind
        let leftovers: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_file_is_an_error_not_empty_state() {
        let d = dir("corrupt");
        let p = d.join("bad.json");
        std::fs::write(&p, b"{ not json").unwrap();
        assert!(read_json::<T>(&p).is_err());
        assert_eq!(read_or_default::<T>(&p), T::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn backup_moves_aside() {
        let d = dir("bak");
        let p = d.join("a.json");
        std::fs::write(&p, b"1").unwrap();
        backup(&p).unwrap();
        assert!(!p.exists());
        assert!(d.join("a.json.bak").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
