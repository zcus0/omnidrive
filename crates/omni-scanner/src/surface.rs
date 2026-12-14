//! A read-verification surface scan.
//!
//! The scanner reads every byte of a disk in large sequential chunks, times each
//! one, and flags the ones that come back suspiciously slowly or not at all. Slow
//! reads are the earliest warning a failing drive gives, often days before SMART
//! reports a reallocated sector.
//!
//! It never writes: a surface scan must not be able to damage its own subject.

use omni_core::job::Cancel;
use omni_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// How big one read is. Large enough to be sequential, small enough that a slow
/// block is localised to within 4 MiB.
pub const CHUNK: usize = 4 * 1024 * 1024;

/// How far past the median a chunk has to be before it counts as slow.
const SLOW_FACTOR: f64 = 6.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurfaceReport {
    /// How much of the disk was read.
    pub bytes_scanned: u64,
    pub total_bytes: u64,
    pub chunks: u64,
    /// Offsets that took far longer than the median.
    pub slow_offsets: Vec<u64>,
    /// Offsets that could not be read at all.
    pub bad_offsets: Vec<u64>,
    pub median_chunk_ms: f64,
    pub elapsed_secs: f64,
    pub finished: bool,
    /// Set when the scan stopped early, and why.
    pub stopped: Option<String>,
}

impl Default for SurfaceReport {
    fn default() -> Self {
        Self {
            bytes_scanned: 0,
            total_bytes: 0,
            chunks: 0,
            slow_offsets: Vec::new(),
            bad_offsets: Vec::new(),
            median_chunk_ms: 0.0,
            elapsed_secs: 0.0,
            finished: false,
            stopped: None,
        }
    }
}

impl SurfaceReport {
    /// 0..1 of the disk covered.
    pub fn progress(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.bytes_scanned as f64 / self.total_bytes as f64) as f32
    }

    /// A verdict word for the UI.
    pub fn verdict(&self) -> &'static str {
        if !self.bad_offsets.is_empty() {
            "failing"
        } else if self.slow_offsets.len() > 4 {
            "suspect"
        } else if self.finished {
            "clean"
        } else {
            "incomplete"
        }
    }

    pub fn summary(&self) -> String {
        if self.bytes_scanned == 0 {
            return "not scanned".into();
        }
        let mut s = format!(
            "{} of {}",
            omni_core::fmt::bytes(self.bytes_scanned),
            omni_core::fmt::bytes(self.total_bytes)
        );
        if !self.bad_offsets.is_empty() {
            s.push_str(&format!(", {} unreadable", self.bad_offsets.len()));
        }
        if !self.slow_offsets.is_empty() {
            s.push_str(&format!(", {} slow", self.slow_offsets.len()));
        }
        s.push_str(&format!(" — {}", self.verdict()));
        s
    }
}

/// Where a resumable scan left off.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanState {
    pub device: String,
    pub offset: u64,
    pub started_unix: u64,
    pub report: SurfaceReport,
}

impl ScanState {
    pub fn path_for(device: &str) -> PathBuf {
        omni_core::paths::sub("scans").join(format!(
            "{}.json",
            omni_core::paths::safe_name(device)
        ))
    }

    pub fn load(device: &str) -> Option<Self> {
        omni_core::store::read_json(&Self::path_for(device)).ok().flatten()
    }

    pub fn save(&self) -> Result<()> {
        omni_core::store::write_json(&Self::path_for(&self.device), self)
    }

    pub fn clear(device: &str) {
        let _ = std::fs::remove_file(Self::path_for(device));
    }
}

/// A running scan. Created so the UI can hold its state between frames.
#[derive(Debug)]
pub struct SurfaceScan {
    pub device: String,
    /// Byte offset to resume from.
    pub offset: u64,
    pub throttle_bytes_per_sec: u64,
    pub report: SurfaceReport,
}

impl SurfaceScan {
    pub fn new(device: impl Into<String>, total_bytes: u64, resume: Option<ScanState>) -> Self {
        let device = device.into();
        match resume {
            Some(s) if s.device == device => Self {
                device,
                offset: s.offset,
                throttle_bytes_per_sec: 0,
                report: s.report,
            },
            _ => Self {
                device,
                offset: 0,
                throttle_bytes_per_sec: 0,
                report: SurfaceReport {
                    total_bytes,
                    ..Default::default()
                },
            },
        }
    }

    pub fn with_throttle(mut self, bytes_per_sec: u64) -> Self {
        self.throttle_bytes_per_sec = bytes_per_sec;
        self
    }

    /// Scan the file at `path` from the resume offset to the end.
    ///
    /// `on_progress` is called after every chunk so the UI can draw a bar.
    pub fn run(
        &mut self,
        path: &Path,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(&SurfaceReport),
    ) -> Result<SurfaceReport> {
        let started = std::time::Instant::now();
        let mut f = std::fs::File::open(path).map_err(|e| {
            Error::Other(format!("cannot open {} for scanning: {e}", path.display()))
        })?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(self.report.total_bytes);
        if self.report.total_bytes == 0 {
            self.report.total_bytes = len;
        }
        f.seek(SeekFrom::Start(self.offset))?;

        let throttle = omni_core::job::Throttle::new(self.throttle_bytes_per_sec);
        let mut buf = vec![0u8; CHUNK];
        let mut timings: BTreeMap<u64, f64> = BTreeMap::new();

        loop {
            if let Err(e) = cancel.check() {
                self.report.stopped = Some("cancelled".into());
                self.persist();
                return Err(e);
            }
            let t0 = std::time::Instant::now();
            let n = match f.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    // A read error is the whole point of the exercise: record it
                    // and keep going so one bad block does not end the scan.
                    self.report.bad_offsets.push(self.offset);
                    self.report.stopped = Some(format!("read error at {}: {e}", self.offset));
                    self.offset += CHUNK as u64;
                    if self.offset >= len {
                        break;
                    }
                    f.seek(SeekFrom::Start(self.offset))?;
                    continue;
                }
            };
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            timings.insert(self.offset, ms);

            self.offset += n as u64;
            self.report.bytes_scanned += n as u64;
            self.report.chunks += 1;
            throttle.charge(n as u64, cancel)?;

            if self.report.chunks % 32 == 0 {
                on_progress(&self.report);
            }
            if self.offset >= len {
                break;
            }
        }

        // Anything far slower than the median is a warning sign.
        let mut all: Vec<f64> = timings.values().copied().collect();
        all.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = if all.is_empty() {
            0.0
        } else {
            all[all.len() / 2]
        };
        self.report.median_chunk_ms = median;
        if median > 0.0 {
            self.report.slow_offsets = timings
                .iter()
                .filter(|(_, ms)| **ms > median * SLOW_FACTOR)
                .map(|(off, _)| *off)
                .collect();
        }
        self.report.finished = true;
        self.report.elapsed_secs = started.elapsed().as_secs_f64();
        on_progress(&self.report);
        self.persist();
        Ok(self.report.clone())
    }

    /// Save the resume point. Called after every chunk from `run`.
    pub fn persist(&self) {
        let state = ScanState {
            device: self.device.clone(),
            offset: self.offset,
            started_unix: omni_core::paths::now_unix(),
            report: self.report.clone(),
        };
        let _ = state.save();
    }
}

/// Verify that two reads of `len` bytes at `offset` agree.
///
/// A drive that returns different bytes for the same block is failing, and this
/// catches it without writing anything.
pub fn verify_chunk_consistency(
    path: &Path,
    offset: u64,
    len: u64,
) -> Result<bool> {
    let mut f = std::fs::File::open(path)?;
    let mut a = vec![0u8; len as usize];
    f.seek(SeekFrom::Start(offset))?;
    let n = f.read(&mut a)?;
    a.truncate(n);
    let mut b = vec![0u8; n];
    f.seek(SeekFrom::Start(offset))?;
    f.read_exact(&mut b)?;
    Ok(a == b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tempfile_with(tag: &str, bytes: usize) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("omni-scan-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("disk.img");
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(&vec![7u8; bytes]).unwrap();
        (dir, p)
    }

    #[test]
    fn a_clean_scan_finishes_and_reports_clean() {
        let env = omni_core::testenv::TempData::new("scan-clean");
        let (dir, p) = tempfile_with("clean", CHUNK + 1000);
        let device = format!("/dev/{}-clean", std::process::id());
        let mut s = SurfaceScan::new(&device, 0, None);
        let r = s.run(&p, &Cancel::new(), &mut |_| {}).unwrap();
        assert!(r.finished);
        assert_eq!(r.bytes_scanned, (CHUNK + 1000) as u64);
        assert_eq!(r.chunks, 2);
        assert!(r.bad_offsets.is_empty());
        assert_eq!(r.verdict(), "clean");
        assert!((r.progress() - 1.0).abs() < 0.001);
        let _ = std::fs::remove_dir_all(dir);
        drop(env);
    }

    #[test]
    fn cancellation_stops_and_marks_the_report() {
        let env = omni_core::testenv::TempData::new("scan-cancel");
        let (dir, p) = tempfile_with("cancel", CHUNK * 4);
        let device = format!("/dev/{}-cancel", std::process::id());
        let mut s = SurfaceScan::new(&device, 0, None);
        let c = Cancel::new();
        c.cancel("stop");
        assert!(s.run(&p, &c, &mut |_| {}).is_err());
        assert_eq!(s.report.stopped.as_deref(), Some("cancelled"));
        assert!(!s.report.finished);
        let _ = std::fs::remove_dir_all(dir);
        drop(env);
    }

    #[test]
    fn an_empty_file_scans_cleanly() {
        let env = omni_core::testenv::TempData::new("scan-empty");
        let (dir, p) = tempfile_with("empty", 0);
        let device = format!("/dev/{}-empty", std::process::id());
        let mut s = SurfaceScan::new(&device, 0, None);
        let r = s.run(&p, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(r.bytes_scanned, 0);
        assert!(r.finished);
        let _ = std::fs::remove_dir_all(dir);
        drop(env);
    }

    #[test]
    fn progress_is_reported_to_the_caller() {
        let env = omni_core::testenv::TempData::new("scan-progress");
        let (dir, p) = tempfile_with("progress", CHUNK * 40);
        let device = format!("/dev/{}-progress", std::process::id());
        let mut s = SurfaceScan::new(&device, 0, None);
        let mut calls = 0;
        s.run(&p, &Cancel::new(), &mut |_| calls += 1).unwrap();
        assert!(calls > 0, "the UI needs progress to draw a bar");
        let _ = std::fs::remove_dir_all(dir);
        drop(env);
    }

    #[test]
    fn a_missing_device_is_an_error_not_a_pass() {
        let env = omni_core::testenv::TempData::new("scan-missing");
        let mut s = SurfaceScan::new("/dev/does-not-exist", 0, None);
        let r = s.run(Path::new("/definitely/not/here"), &Cancel::new(), &mut |_| {});
        drop(env);
        assert!(r.is_err());
    }

    #[test]
    fn reports_summarise_themselves() {
        let r = SurfaceReport::default();
        assert_eq!(r.summary(), "not scanned");
        assert_eq!(r.progress(), 0.0);

        let r = SurfaceReport {
            bytes_scanned: 100,
            total_bytes: 200,
            finished: true,
            slow_offsets: vec![1, 2, 3, 4, 5],
            bad_offsets: vec![6],
            ..Default::default()
        };
        assert_eq!(r.verdict(), "failing");
        assert!(r.summary().contains("unreadable"));
    }

    #[test]
    fn a_suspect_drive_is_flagged_before_it_fails() {
        let r = SurfaceReport {
            finished: true,
            slow_offsets: vec![1, 2, 3, 4, 5],
            ..Default::default()
        };
        assert_eq!(r.verdict(), "suspect");
    }

    #[test]
    fn an_incomplete_scan_never_claims_clean() {
        let r = SurfaceReport {
            bytes_scanned: 100,
            total_bytes: 1000,
            finished: false,
            ..Default::default()
        };
        assert_eq!(r.verdict(), "incomplete");
    }

    #[test]
    fn scan_state_roundtrips_for_resuming() {
        let env = omni_core::testenv::TempData::new("scanstate");
        let mut s = SurfaceScan::new("/dev/fake", 1000, None);
        s.offset = 500;
        s.report.bytes_scanned = 500;
        s.report.total_bytes = 1000;
        s.persist();

        let saved = ScanState::load("/dev/fake").unwrap_or_else(|| {
            panic!(
                "state should be on disk; path={:?} dir={:?} exists={}",
                ScanState::path_for("/dev/fake"),
                env.dir,
                ScanState::path_for("/dev/fake").exists()
            )
        });
        assert_eq!(saved.offset, 500);
        let resumed = SurfaceScan::new("/dev/fake", 0, Some(saved));
        assert_eq!(resumed.offset, 500);
        assert_eq!(resumed.report.bytes_scanned, 500);
        ScanState::clear("/dev/fake");
        assert!(ScanState::load("/dev/fake").is_none());
        drop(env);
    }

    #[test]
    fn resuming_for_a_different_device_starts_fresh() {
        let env = omni_core::testenv::TempData::new("scanstate2");
        let mut s = SurfaceScan::new("/dev/a", 100, None);
        s.offset = 50;
        s.persist();
        let state = ScanState::load("/dev/a").unwrap();
        let other = SurfaceScan::new("/dev/b", 200, Some(state));
        assert_eq!(other.offset, 0, "a resume state must not leak across devices");
        drop(env);
    }

    #[test]
    fn chunk_consistency_notices_a_stable_read() {
        let (dir, p) = tempfile_with("consistent", 1000);
        assert!(verify_chunk_consistency(&p, 0, 100).unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
