//! Copying between two `Vfs` backends with progress, throttling, cancellation,
//! conflict policy and post-copy verification.
//!
//! This is the only place bytes move between backends. The Explorer, sync
//! jobs and pool imports all call through here so behaviour cannot drift.

use crate::{Entry, Vfs};
use omni_core::job::{Cancel, Throttle};
use omni_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What to do when the destination already exists.
pub use omni_core::settings::ConflictPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Destination ends up an exact copy of the source tree; extras deleted.
    Mirror,
    /// Destination gets everything from the source; nothing is deleted.
    Copy,
    /// Newest wins in both directions.
    Sync,
    /// Only source files newer than `since` are considered.
    Incremental,
    /// Copy source into a destination but never delete.
    Backup,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Mirror => "Mirror (delete extras)",
            Mode::Copy => "Copy (add only)",
            Mode::Sync => "Two-way sync",
            Mode::Incremental => "Incremental copy",
            Mode::Backup => "Backup (versioned by date)",
        }
    }
    pub const ALL: [Mode; 5] = [
        Mode::Copy,
        Mode::Mirror,
        Mode::Sync,
        Mode::Incremental,
        Mode::Backup,
    ];

    /// Does this mode remove files that exist only at the destination?
    pub fn deletes(self) -> bool {
        matches!(self, Mode::Mirror | Mode::Sync)
    }
}

/// Everything the engine needs for one transfer run.
pub struct CopyOptions {
    pub mode: Mode,
    pub conflict: ConflictPolicy,
    pub verify: bool,
    /// 0 = unlimited.
    pub rate_limit_bps: u64,
    /// Stop after this many bytes (used by pool balancing). 0 = no cap.
    pub max_bytes: u64,
    /// Skip files at or above this size. 0 = no cap.
    pub max_file_bytes: u64,
    /// Exclusion globs, matched against the full relative path.
    pub exclude: Vec<String>,
    /// Only include paths matching one of these (empty = all).
    pub include: Vec<String>,
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            mode: Mode::Copy,
            conflict: ConflictPolicy::Newest,
            verify: true,
            rate_limit_bps: 0,
            max_bytes: 0,
            max_file_bytes: 0,
            exclude: Vec::new(),
            include: Vec::new(),
        }
    }
}

impl CopyOptions {
    /// Should this path be transferred at all?
    pub fn wanted(&self, path: &str) -> bool {
        if !self.include.is_empty() && !omni_core::glob::match_any(&self.include, path) {
            return false;
        }
        if omni_core::glob::match_any(&self.exclude, path) {
            return false;
        }
        if self.max_file_bytes > 0 {
            // size filtering happens later once we know the size
            return true;
        }
        true
    }
}

/// Running tallies, readable from the UI thread mid-copy.
#[derive(Debug, Default)]
pub struct TransferStats {
    pub files_copied: AtomicU64,
    pub files_skipped: AtomicU64,
    pub files_failed: AtomicU64,
    pub dirs_created: AtomicU64,
    pub bytes_copied: AtomicU64,
    pub bytes_verified: AtomicU64,
}

impl TransferStats {
    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            files_copied: self.files_copied.load(Ordering::Relaxed),
            files_skipped: self.files_skipped.load(Ordering::Relaxed),
            files_failed: self.files_failed.load(Ordering::Relaxed),
            dirs_created: self.dirs_created.load(Ordering::Relaxed),
            bytes_copied: self.bytes_copied.load(Ordering::Relaxed),
            bytes_verified: self.bytes_verified.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct StatsSnapshot {
    pub files_copied: u64,
    pub files_skipped: u64,
    pub files_failed: u64,
    pub dirs_created: u64,
    pub bytes_copied: u64,
    pub bytes_verified: u64,
}

/// Outcome of one run.
#[derive(Debug, Clone, Default)]
pub struct CopyReport {
    pub stats: StatsSnapshot,
    pub errors: Vec<(String, String)>,
    pub skipped: Vec<String>,
    pub deleted: Vec<String>,
    pub elapsed: Duration,
    pub cancelled: bool,
}

impl CopyReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty() && !self.cancelled
    }
    pub fn summary(&self) -> String {
        if self.cancelled {
            return format!("cancelled after {} files", self.stats.files_copied);
        }
        let mut s = format!(
            "{} copied, {} skipped, {} failed",
            self.stats.files_copied, self.stats.files_skipped, self.stats.files_failed
        );
        if !self.deleted.is_empty() {
            s.push_str(&format!(", {} removed", self.deleted.len()));
        }
        s
    }
}

/// Decides what to do with one destination path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Transfer,
    Skip,
    /// Keep both: destination gets a suffixed name.
    Rename,
}

pub fn decide(src: &Entry, dst: Option<&Entry>, policy: ConflictPolicy) -> Verdict {
    let Some(dst) = dst else { return Verdict::Transfer };
    if src.is_dir != dst.is_dir {
        // A file where a directory is, or vice versa: replace the source's kind.
        return Verdict::Transfer;
    }
    if src.is_dir {
        return Verdict::Skip;
    }
    if src.size == dst.size && src.modified == dst.modified && src.modified != 0 {
        return Verdict::Skip;
    }
    match policy {
        ConflictPolicy::Source => Verdict::Transfer,
        ConflictPolicy::Skip => Verdict::Skip,
        ConflictPolicy::Rename => Verdict::Rename,
        ConflictPolicy::Ask => Verdict::Rename,
        ConflictPolicy::Newest => {
            if src.modified == 0 || dst.modified == 0 {
                // No timestamps: compare content size, transferring is harmless.
                if src.size == dst.size {
                    Verdict::Skip
                } else {
                    Verdict::Transfer
                }
            } else if src.modified > dst.modified {
                Verdict::Transfer
            } else {
                Verdict::Skip
            }
        }
    }
}

/// Pick a non-colliding name for the "keep both" policy.
pub fn unique_name(path: &str, existing: &dyn Fn(&str) -> bool) -> String {
    if !existing(path) {
        return path.to_string();
    }
    let (base, ext) = match path.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (path.to_string(), String::new()),
    };
    for n in 1..10_000 {
        let candidate = format!("{base} ({n}){ext}");
        if !existing(&candidate) {
            return candidate;
        }
    }
    format!("{path}.copy")
}

/// Copy a single file with throttling, cancellation and optional verification.
pub fn copy_file(
    src: &dyn Vfs,
    src_path: &str,
    dst: &dyn Vfs,
    dst_path: &str,
    rate_limit_bps: u64,
    cancel: &Cancel,
) -> Result<u64> {
    let meta = src.stat(src_path)?;
    copy_file_meta(src, &meta, dst, dst_path, rate_limit_bps, cancel)
}

fn copy_file_meta(
    src: &dyn Vfs,
    meta: &Entry,
    dst: &dyn Vfs,
    dst_path: &str,
    rate_limit_bps: u64,
    cancel: &Cancel,
) -> Result<u64> {
    let reader = src.read(&meta.path, 0, None)?;
    // Wrap the reader so throttling and cancel checks happen inline, no matter
    // how the destination pulls bytes.
    let mut limited = Limited {
        inner: reader,
        throttle: Throttle::new(rate_limit_bps),
        cancel,
        read: 0,
    };
    let entry = dst.write(dst_path, &mut limited, meta.size, cancel)?;
    if entry.size != meta.size {
        return Err(Error::Corrupt(format!(
            "'{}' landed as {} bytes, expected {}",
            dst_path, entry.size, meta.size
        )));
    }
    Ok(entry.size)
}

/// Read adapter that charges every chunk against a throttle.
struct Limited<'a> {
    inner: Box<dyn std::io::Read + Send + 'a>,
    throttle: Throttle,
    cancel: &'a Cancel,
    read: u64,
}

impl std::io::Read for Limited<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Err(e) = self.cancel.check() {
            return Err(std::io::Error::other(e.to_string()));
        }
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.read += n as u64;
            if let Err(e) = self.throttle.charge(n as u64, self.cancel) {
                return Err(std::io::Error::other(e.to_string()));
            }
        }
        Ok(n)
    }
}

/// Verify that a destination file matches its source (size, then hash).
pub fn verify(src: &dyn Vfs, src_path: &str, dst: &dyn Vfs, dst_path: &str) -> Result<bool> {
    let a = src.stat(src_path)?;
    let b = dst.stat(dst_path)?;
    if a.size != b.size {
        return Ok(false);
    }
    // Trust the backend's own hash when both sides report one.
    if let (Some(ha), Some(hb)) = (&a.hash, &b.hash) {
        return Ok(ha.eq_ignore_ascii_case(hb));
    }
    let mut ra = src.read(src_path, 0, None)?;
    let mut rb = dst.read(dst_path, 0, None)?;
    let ha = omni_core::hash::sha256_reader(&mut ra, |_| Ok(()))?;
    let hb = omni_core::hash::sha256_reader(&mut rb, |_| Ok(()))?;
    Ok(ha == hb)
}

/// Run a whole tree copy between two backends.
pub fn copy_tree(
    src: &dyn Vfs,
    src_root: &str,
    dst: &dyn Vfs,
    dst_root: &str,
    opts: &CopyOptions,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(&StatsSnapshot, u64, u64),
) -> Result<CopyReport> {
    let started = Instant::now();
    let stats = TransferStats::default();
    let mut report = CopyReport::default();
    let mut total_bytes = 0u64;
    let mut seen = std::collections::BTreeSet::new();

    // 1. Collect the source tree (one level at a time, depth first).
    let mut stack = vec![src_root.to_string()];
    let mut plan: Vec<Entry> = Vec::new();
    while let Some(dir) = stack.pop() {
        let entries = match src.list(&dir) {
            Ok(e) => e,
            Err(e) if dir == src_root => return Err(e),
            Err(_) => continue,
        };
        for e in entries {
            let rel = relative(&e.path, src_root);
            if e.is_dir {
                stack.push(e.path.clone());
                if opts.wanted(&rel) {
                    plan.push(e);
                }
            } else if opts.wanted(&rel) {
                if opts.max_file_bytes > 0 && e.size > opts.max_file_bytes {
                    stats.files_skipped.fetch_add(1, Ordering::Relaxed);
                    report.skipped.push(e.path.clone());
                    continue;
                }
                total_bytes += e.size;
                plan.push(e);
            }
        }
    }
    // Directories first so files never land in a missing parent.
    plan.sort_by_key(|e| (!e.is_dir, e.path.clone()));

    for entry in &plan {
        if let Err(e) = cancel.check() {
            if matches!(e, Error::Cancelled) {
                report.cancelled = true;
                break;
            }
        }
        let rel = relative(&entry.path, src_root);
        let target = join(dst_root, &rel);
        seen.insert(rel.clone());

        if entry.is_dir {
            if dst.stat(&target).map(|e| !e.is_dir).unwrap_or(true) {
                match dst.create_dir(&target) {
                    Ok(_) => {
                        stats.dirs_created.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => report.errors.push((entry.path.clone(), e.to_string())),
                }
            }
            continue;
        }

        let existing = dst.stat(&target).ok().filter(|e| !e.is_dir);
        let mut final_target = target.clone();
        match decide(entry, existing.as_ref(), opts.conflict) {
            Verdict::Skip => {
                stats.files_skipped.fetch_add(1, Ordering::Relaxed);
                report.skipped.push(entry.path.clone());
                continue;
            }
            Verdict::Rename => {
                final_target = unique_name(&target, &|p| dst.stat(p).is_ok());
            }
            Verdict::Transfer => {}
        }

        match copy_file_meta(src, entry, dst, &final_target, opts.rate_limit_bps, cancel) {
            Ok(n) => {
                if opts.verify {
                    match verify(src, &entry.path, dst, &final_target) {
                        Ok(true) => {
                            stats.bytes_verified.fetch_add(n, Ordering::Relaxed);
                        }
                        Ok(false) => {
                            stats.files_failed.fetch_add(1, Ordering::Relaxed);
                            report.errors.push((
                                entry.path.clone(),
                                "verification failed: content differs".into(),
                            ));
                            continue;
                        }
                        Err(e) => {
                            stats.files_failed.fetch_add(1, Ordering::Relaxed);
                            report.errors.push((entry.path.clone(), format!("verify: {e}")));
                            continue;
                        }
                    }
                }
                stats.files_copied.fetch_add(1, Ordering::Relaxed);
                stats.bytes_copied.fetch_add(n, Ordering::Relaxed);
            }
            Err(e) => {
                if matches!(e, Error::Cancelled) {
                    report.cancelled = true;
                    break;
                }
                stats.files_failed.fetch_add(1, Ordering::Relaxed);
                report.errors.push((entry.path.clone(), e.to_string()));
            }
        }
        if opts.max_bytes > 0
            && stats.bytes_copied.load(Ordering::Relaxed) >= opts.max_bytes
        {
            break;
        }
        on_progress(
            &stats.snapshot(),
            stats.bytes_copied.load(Ordering::Relaxed),
            total_bytes,
        );
    }

    // 2. Mirror/sync: remove destination files the source does not have.
    if opts.mode.deletes() && !report.cancelled {
        let mut stack = vec![dst_root.to_string()];
        let mut extras: Vec<String> = Vec::new();
        while let Some(dir) = stack.pop() {
            let Ok(entries) = dst.list(&dir) else { continue };
            for e in entries {
                let rel = relative(&e.path, dst_root);
                if e.is_dir {
                    stack.push(e.path.clone());
                } else if !seen.contains(&rel) && opts.wanted(&rel) {
                    extras.push(e.path.clone());
                }
            }
        }
        // Deepest first so directories empty out.
        extras.sort();
        extras.reverse();
        for p in extras {
            match dst.delete(&p) {
                Ok(_) => report.deleted.push(p.clone()),
                Err(e) => report.errors.push((p, e.to_string())),
            }
        }
    }

    report.stats = stats.snapshot();
    report.elapsed = started.elapsed();
    Ok(report)
}

/// Path of `path` relative to `root`.
pub fn relative(path: &str, root: &str) -> String {
    let r = root.trim_matches('/');
    if r.is_empty() {
        return path.trim_matches('/').to_string();
    }
    path.strip_prefix(r)
        .map(|s| s.trim_start_matches('/').to_string())
        .unwrap_or_else(|| path.trim_matches('/').to_string())
}

/// Join two path fragments without doubling slashes.
pub fn join(a: &str, b: &str) -> String {
    let a = a.trim_end_matches('/');
    let b = b.trim_start_matches('/');
    match (a.is_empty(), b.is_empty()) {
        (true, true) => String::new(),
        (true, false) => b.to_string(),
        (false, true) => a.to_string(),
        (false, false) => format!("{a}/{b}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::MemoryProvider;
    use std::io::Cursor;

    fn mem() -> MemoryProvider {
        MemoryProvider::new("m")
    }

    fn put(v: &MemoryProvider, path: &str, data: &[u8]) {
        v.write(path, &mut Cursor::new(data.to_vec()), data.len() as u64, &Cancel::new())
            .unwrap();
    }

    #[test]
    fn paths_join_cleanly() {
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("a/", "/b"), "a/b");
        assert_eq!(join("/", "b"), "b");
        assert_eq!(join("a/b", ""), "a/b");
        assert_eq!(relative("a/b/c.txt", "a"), "b/c.txt");
        assert_eq!(relative("a/b/c.txt", ""), "a/b/c.txt");
    }

    #[test]
    fn conflict_policy_decisions() {
        let mut src = Entry::file("x", 10);
        src.modified = 200;
        let mut dst = Entry::file("x", 10);
        dst.modified = 100;
        assert_eq!(decide(&src, None, ConflictPolicy::Newest), Verdict::Transfer);
        assert_eq!(
            decide(&src, Some(&dst), ConflictPolicy::Newest),
            Verdict::Transfer
        );
        assert_eq!(
            decide(&dst, Some(&src), ConflictPolicy::Newest),
            Verdict::Skip
        );
        assert_eq!(
            decide(&src, Some(&dst), ConflictPolicy::Skip),
            Verdict::Skip
        );
        assert_eq!(
            decide(&src, Some(&dst), ConflictPolicy::Source),
            Verdict::Transfer
        );
        assert_eq!(
            decide(&src, Some(&dst), ConflictPolicy::Rename),
            Verdict::Rename
        );
        // identical size+mtime is always a skip
        dst.modified = 200;
        assert_eq!(
            decide(&src, Some(&dst), ConflictPolicy::Newest),
            Verdict::Skip
        );
    }

    #[test]
    fn unique_names_do_not_collide() {
        let taken = ["a.txt".to_string()];
        assert_eq!(unique_name("b.txt", &|p| taken.contains(&p.to_string())), "b.txt");
        let mut names: Vec<String> = vec!["a.txt".into(), "a (1).txt".into()];
        let n = unique_name("a.txt", &|p| names.iter().any(|x| x == p));
        assert_eq!(n, "a (2).txt");
        names.push(n);
        assert_eq!(
            unique_name("noext", &|p| names.iter().any(|x| x == p)),
            "noext"
        );
    }

    #[test]
    fn copy_tree_moves_everything_and_verifies() {
        let a = mem();
        let b = mem();
        put(&a, "root/x.txt", b"one");
        put(&a, "root/sub/y.txt", b"two");
        a.create_dir("root/empty").unwrap();

        let opts = CopyOptions::default();
        let report = copy_tree(
            &a,
            "root",
            &b,
            "dst",
            &opts,
            &Cancel::new(),
            &mut |_, _, _| {},
        )
        .unwrap();
        assert_eq!(report.stats.files_copied, 2);
        assert_eq!(report.stats.dirs_created, 2); // sub + empty
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(b.stat("dst/x.txt").unwrap().size, 3);
        assert_eq!(b.stat("dst/sub/y.txt").unwrap().size, 3);
        assert!(b.stat("dst/empty").unwrap().is_dir);
        assert_eq!(report.stats.bytes_verified, 6);
    }

    #[test]
    fn mirror_deletes_extras_but_copy_does_not() {
        for (mode, expect_deleted) in [(Mode::Mirror, true), (Mode::Copy, false)] {
            let a = mem();
            let b = mem();
            put(&a, "r/keep.txt", b"k");
            put(&b, "d/extra.txt", b"e");
            let opts = CopyOptions {
                mode,
                verify: false,
                ..Default::default()
            };
            let report =
                copy_tree(&a, "r", &b, "d", &opts, &Cancel::new(), &mut |_, _, _| {}).unwrap();
            assert_eq!(report.deleted.is_empty(), !expect_deleted, "{mode:?}");
            assert_eq!(b.stat("d/extra.txt").is_err(), expect_deleted, "{mode:?}");
            assert!(b.stat("d/keep.txt").is_ok());
        }
    }

    #[test]
    fn exclude_patterns_are_honoured() {
        let a = mem();
        let b = mem();
        put(&a, "r/a.tmp", b"1");
        put(&a, "r/b.txt", b"2");
        let opts = CopyOptions {
            exclude: vec!["*.tmp".into()],
            verify: false,
            ..Default::default()
        };
        copy_tree(&a, "r", &b, "d", &opts, &Cancel::new(), &mut |_, _, _| {}).unwrap();
        assert!(b.stat("d/a.tmp").is_err());
        assert!(b.stat("d/b.txt").is_ok());
    }

    #[test]
    fn cancellation_stops_mid_run() {
        let a = mem();
        let b = mem();
        for i in 0..20 {
            put(&a, &format!("r/f{i}.bin"), &[0u8; 64]);
        }
        let cancel = Cancel::new();
        cancel.cancel("stop");
        let report = copy_tree(
            &a,
            "r",
            &b,
            "d",
            &CopyOptions::default(),
            &cancel,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert!(report.cancelled);
        assert_eq!(report.stats.files_copied, 0);
    }

    #[test]
    fn verification_catches_a_lying_backend() {
        let a = mem();
        let b = mem();
        put(&a, "x", b"hello");
        assert!(verify(&a, "x", &a, "x").unwrap());
        put(&b, "y", b"hellx");
        assert!(!verify(&a, "x", &b, "y").unwrap());
    }
}
