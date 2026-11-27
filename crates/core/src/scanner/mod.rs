//! Disk health: SMART data, surface scans and emergency evacuation.
//!
//! SMART is read through `smartctl` when it is installed. When it is not, the
//! UI shows "SMART unavailable" instead of pretending the disk is healthy.

use crate::pool::Pool;
use crate::Result;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SmartInfo {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub temperature_c: Option<i64>,
    pub power_on_hours: Option<u64>,
    pub healthy: Option<bool>,
    pub raw_available: bool,
}

pub fn parse_smart_json(txt: &str) -> SmartInfo {
    let v: serde_json::Value = serde_json::from_str(txt).unwrap_or(serde_json::Value::Null);
    SmartInfo {
        model: v["model_name"].as_str().map(|s| s.into()),
        serial: v["serial_number"].as_str().map(|s| s.into()),
        temperature_c: v["temperature"]["current"].as_i64(),
        power_on_hours: v["power_on_time"]["hours"].as_u64(),
        healthy: v["smart_status"]["passed"].as_bool(),
        raw_available: true,
    }
}

/// Read SMART data for a device using the bundled (or system) smartctl.
pub fn read_smart(device: &str) -> SmartInfo {
    let Some(bin) = crate::tools::smartctl_bin() else {
        return SmartInfo::default();
    };
    match Command::new(bin).args(["-j", "-a", device]).output() {
        Ok(o) => {
            let s = String::from_utf8_lossy(&o.stdout);
            if s.trim().is_empty() {
                SmartInfo::default()
            } else {
                parse_smart_json(&s)
            }
        }
        Err(_) => SmartInfo::default(),
    }
}

/// Is smartctl available (bundled or system)?
pub fn smartctl_available() -> bool {
    crate::tools::smartctl_available()
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct SurfaceReport {
    pub files_checked: usize,
    pub bytes_checked: u64,
    pub bad_files: Vec<String>,
    pub finished: bool,
}

/// Read-verify every file under root in chunks; throttle = bytes/sec cap.
pub fn surface_scan(root: &Path, throttle_bytes_per_sec: u64) -> Result<SurfaceReport> {
    let rep = surface_scan_with(root, throttle_bytes_per_sec, &mut |_, _| {})?;
    Ok(rep)
}

/// Same as [`surface_scan`] but reports progress through a callback.
pub fn surface_scan_with(
    root: &Path,
    throttle_bytes_per_sec: u64,
    progress: &mut dyn FnMut(usize, u64),
) -> Result<SurfaceReport> {
    let mut rep = SurfaceReport::default();
    let files = crate::walk_files(root);
    let total = files.len();
    for (idx, p) in files.iter().enumerate() {
        progress(idx, total as u64);
        let mut f = match std::fs::File::open(p) {
            Ok(f) => f,
            Err(_) => {
                rep.bad_files.push(p.to_string_lossy().into());
                continue;
            }
        };
        let mut buf = [0u8; 65536];
        loop {
            match f.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    rep.bytes_checked += n as u64;
                    if throttle_bytes_per_sec > 0 {
                        std::thread::sleep(std::time::Duration::from_micros(
                            (n as u64 * 1_000_000) / throttle_bytes_per_sec.max(1),
                        ));
                    }
                }
                Err(_) => {
                    rep.bad_files.push(p.to_string_lossy().into());
                    break;
                }
            }
        }
        rep.files_checked += 1;
    }
    progress(total, total as u64);
    rep.finished = true;
    Ok(rep)
}

/// Evacuate a damaged disk: every file that only exists there is copied to a
/// healthy disk of the same pool, then the disk is flagged as damaged.
pub fn evacuate(pool: &mut Pool, damaged_disk_id: &str) -> Result<usize> {
    let idx = pool
        .disks
        .iter()
        .position(|d| d.id == damaged_disk_id)
        .ok_or_else(|| crate::OmniError::NotFound(damaged_disk_id.into()))?;
    let damaged_root = pool.pool_root(&pool.disks[idx]);
    let files: Vec<String> = crate::walk_files(&damaged_root)
        .iter()
        .map(|p| {
            p.strip_prefix(&damaged_root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .filter(|f| f != "pool.json")
        .collect();

    let index = pool.file_index();
    let mut moved = 0;
    for rel in files {
        let copies = index.get(&rel).map(|f| f.copies.len()).unwrap_or(1);
        if copies > 1 {
            continue; // still safe elsewhere
        }
        let data = std::fs::read(damaged_root.join(&rel))?;
        pool.import_bytes(&rel, &data)?;
        moved += 1;
    }
    if let Some(d) = pool.disk_mut(damaged_disk_id) {
        d.damaged = true;
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_smart() {
        let s = parse_smart_json(
            r#"{"model_name":"Samsung SSD 990","serial_number":"S123","temperature":{"current":41},"power_on_time":{"hours":100},"smart_status":{"passed":true}}"#,
        );
        assert_eq!(s.temperature_c, Some(41));
        assert_eq!(s.healthy, Some(true));
    }

    #[test]
    fn smart_missing_graceful() {
        let s = read_smart("/dev/does-not-exist-omni");
        assert!(!s.raw_available || s.model.is_none());
    }

    #[test]
    fn surface_scan_reports_bytes() {
        let base = std::env::temp_dir().join(format!("omni-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("a.bin"), vec![7u8; 2048]).unwrap();
        let rep = surface_scan(&base, 0).unwrap();
        assert_eq!(rep.files_checked, 1);
        assert!(rep.bytes_checked >= 2048);
        assert!(rep.finished);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn evacuation_moves_files_off_damaged_disk() {
        let base = std::env::temp_dir().join(format!("omni-evac-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let mut pool = Pool::new("p");
        pool.add_disk("bad", "Bad", base.join("bad")).unwrap();
        pool.add_disk("good", "Good", base.join("good")).unwrap();
        pool.duplication = 1;
        pool.import_bytes("keep.txt", b"precious").unwrap();

        let moved = evacuate(&mut pool, "bad").unwrap();
        assert_eq!(moved, 1);
        assert_eq!(pool.read_file("keep.txt").unwrap(), b"precious");
        assert!(pool.disk("bad").unwrap().damaged);
        let _ = std::fs::remove_dir_all(&base);
    }
}
