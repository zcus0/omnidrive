//! Running a sync job, with a dry run that says exactly what would happen.
//!
//! Deletions are only ever planned against a saved snapshot: a file that is
//! missing now but was not present last time has *not* been deleted, it was never
//! there. That distinction is what stops a two-way sync from eating data.

use crate::job::{Endpoint, JobState, RunRecord, SyncJob};
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::transfer::{self, ConflictPolicy, CopyOptions, Mode};
use omni_vfs::Vfs;
use std::time::Instant;

/// One planned change, before anything is touched.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedAction {
    pub kind: ActionKind,
    pub path: String,
    pub size: u64,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    CopySrcToDst,
    CopyDstToSrc,
    DeleteAtDst,
    DeleteAtSrc,
    Skip,
}

impl ActionKind {
    pub fn label(self) -> &'static str {
        match self {
            ActionKind::CopySrcToDst => "copy →",
            ActionKind::CopyDstToSrc => "← copy",
            ActionKind::DeleteAtDst => "delete dst",
            ActionKind::DeleteAtSrc => "delete src",
            ActionKind::Skip => "skip",
        }
    }
    pub fn deletes(self) -> bool {
        matches!(self, ActionKind::DeleteAtDst | ActionKind::DeleteAtSrc)
    }
}

/// What a dry run reports.
#[derive(Debug, Clone, Default)]
pub struct DryRun {
    pub actions: Vec<PlannedAction>,
    pub bytes: u64,
    pub to_delete: usize,
}

impl DryRun {
    pub fn summary(&self) -> String {
        if self.actions.is_empty() {
            return "nothing to do — both sides already match".into();
        }
        let copies = self.actions.iter().filter(|a| !a.kind.deletes() && a.kind != ActionKind::Skip).count();
        format!(
            "{} file(s) to copy ({}), {} to delete",
            copies,
            omni_core::fmt::bytes(self.bytes),
            self.to_delete
        )
    }
}

fn mode_of(job: &SyncJob) -> Mode {
    match job.mode.as_str() {
        "mirror" => Mode::Mirror,
        "sync" => Mode::Sync,
        "incremental" => Mode::Incremental,
        "backup" => Mode::Backup,
        _ => Mode::Copy,
    }
}

fn policy_of(job: &SyncJob) -> ConflictPolicy {
    match job.conflict.as_str() {
        "source" => ConflictPolicy::Source,
        "skip" => ConflictPolicy::Skip,
        "rename" => ConflictPolicy::Rename,
        "ask" => ConflictPolicy::Ask,
        _ => ConflictPolicy::Newest,
    }
}

/// Snapshot one side: path -> (size, mtime), files only.
///
/// A missing destination is not an error: syncing into a folder that does not
/// exist yet is the normal first run. A missing *source* is an error.
pub fn snapshot(
    vfs: &dyn Vfs,
    root: &str,
) -> Result<std::collections::BTreeMap<String, (u64, u64)>> {
    snapshot_opt(vfs, root, false)
}

fn snapshot_opt(
    vfs: &dyn Vfs,
    root: &str,
    allow_missing: bool,
) -> Result<std::collections::BTreeMap<String, (u64, u64)>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![root.to_string()];
    while let Some(dir) = stack.pop() {
        let entries = match vfs.list(&dir) {
            Ok(e) => e,
            Err(_) if dir != root => continue,
            Err(e) if allow_missing => {
                let _ = e;
                return Ok(out);
            }
            Err(e) => return Err(e),
        };
        for e in entries {
            let rel = transfer::relative(&e.path, root);
            if e.is_dir {
                stack.push(e.path.clone());
            } else {
                out.insert(rel, (e.size, e.modified));
            }
        }
    }
    Ok(out)
}

/// Work out what a run would do, without doing it.
pub fn dry_run(
    job: &SyncJob,
    src: &dyn Vfs,
    dst: &dyn Vfs,
) -> Result<DryRun> {
    let src_files = snapshot(src, &job.src.path)?;
    let dst_files = snapshot_opt(dst, &job.dst.path, true)?;
    let mode = mode_of(job);

    let mut out = DryRun::default();
    let excluded = |p: &str| omni_core::glob::match_any(&job.exclude, p);

    // Everything on the source.
    for (path, (size, mtime)) in &src_files {
        if excluded(path) {
            continue;
        }
        match dst_files.get(path) {
            None => {
                out.actions.push(PlannedAction {
                    kind: ActionKind::CopySrcToDst,
                    path: path.clone(),
                    size: *size,
                    reason: "new at the destination".into(),
                });
                out.bytes += size;
            }
            Some((dsize, _dmtime)) if dsize != size => {
                out.actions.push(PlannedAction {
                    kind: ActionKind::CopySrcToDst,
                    path: path.clone(),
                    size: *size,
                    reason: format!(
                        "differs ({} vs {})",
                        omni_core::fmt::bytes(*size),
                        omni_core::fmt::bytes(*dsize)
                    ),
                });
                out.bytes += size;
            }
            Some((dsize, dmtime)) if mtime > dmtime && *dmtime != 0 => {
                out.actions.push(PlannedAction {
                    kind: ActionKind::CopySrcToDst,
                    path: path.clone(),
                    size: *size,
                    reason: "newer at the source".into(),
                });
                out.bytes += size;
            }
            Some(_) => {
                // Same size and time: nothing to move.
            }
        }
    }

    // Two-way: files that only exist at the destination come back.
    if mode == Mode::Sync {
        for (path, (size, mtime)) in &dst_files {
            if excluded(path) || src_files.contains_key(path) {
                continue;
            }
            // Deleted at the source since the last run? Then delete it here too.
            let was_on_src = job.state.src.contains_key(path);
            if was_on_src && !src_files.contains_key(path) {
                out.actions.push(PlannedAction {
                    kind: ActionKind::DeleteAtDst,
                    path: path.clone(),
                    size: *size,
                    reason: "deleted at the source since the last run".into(),
                });
                out.to_delete += 1;
                continue;
            }
            out.actions.push(PlannedAction {
                kind: ActionKind::CopyDstToSrc,
                path: path.clone(),
                size: *size,
                reason: "only at the destination".into(),
            });
            out.bytes += size;
            let _ = mtime;
        }
        // And the mirror case: deleted at the destination.
        for path in job.state.dst.keys() {
            if dst_files.contains_key(path) || src_files.contains_key(path) == false {
                continue;
            }
            if !src_files.contains_key(path) && job.state.dst.contains_key(path) {
                out.actions.push(PlannedAction {
                    kind: ActionKind::DeleteAtSrc,
                    path: path.clone(),
                    size: 0,
                    reason: "deleted at the destination since the last run".into(),
                });
                out.to_delete += 1;
            }
        }
    }

    // Mirror: anything at the destination that the source does not have goes.
    if mode == Mode::Mirror {
        for (path, (size, _)) in &dst_files {
            if excluded(path) || src_files.contains_key(path) {
                continue;
            }
            out.actions.push(PlannedAction {
                kind: ActionKind::DeleteAtDst,
                path: path.clone(),
                size: *size,
                reason: "not present at the source".into(),
            });
            out.to_delete += 1;
        }
    }

    out.actions.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Run a job to completion.
pub fn run(
    job: &mut SyncJob,
    src: &dyn Vfs,
    dst: &dyn Vfs,
    cancel: &Cancel,
) -> Result<RunRecord> {
    let started = Instant::now();
    let mode = mode_of(job);
    let plan = dry_run(job, src, dst)?;

    // A two-way run must not let the forward pass delete: files that exist only
    // at the destination are about to be copied back, and a mirror-delete would
    // destroy them a moment before. Deletions for two-way are decided once, from
    // the plan, further down.
    let opts = CopyOptions {
        mode: if mode == Mode::Sync { Mode::Copy } else { mode },
        conflict: policy_of(job),
        verify: true,
        rate_limit_bps: 0,
        max_bytes: 0,
        max_file_bytes: 0,
        exclude: job.exclude.clone(),
        include: job.include.clone(),
    };

    let mut copied = 0u64;
    let mut failed = 0u64;
    let mut bytes = 0u64;
    let mut problems: Vec<String> = Vec::new();

    // Copies in both directions.
    let report = transfer::copy_tree(
        src,
        &job.src.path,
        dst,
        &job.dst.path,
        &opts,
        cancel,
        &mut |_, _, _| {},
    )?;
    copied += report.stats.files_copied;
    failed += report.stats.files_failed;
    bytes += report.stats.bytes_copied;
    problems.extend(report.errors.iter().map(|(p, e)| format!("{p}: {e}")));

    if mode == Mode::Sync {
        for a in plan.actions.iter().filter(|a| a.kind == ActionKind::CopyDstToSrc) {
            cancel.check()?;
            let from = transfer::join(&job.dst.path, &a.path);
            let to = transfer::join(&job.src.path, &a.path);
            // The destination side of a copy back needs its folder to exist.
            if let Some(parent) = Some(omni_vfs::parent(&to)) {
                if !parent.is_empty() {
                    let _ = src.create_dir(parent);
                }
            }
            match transfer::copy_file(dst, &from, src, &to, 0, cancel) {
                Ok(n) => {
                    copied += 1;
                    bytes += n;
                }
                Err(e) => {
                    failed += 1;
                    problems.push(format!("← {}: {e}", a.path));
                }
            }
        }
    }

    // Deletions last: if a copy failed, nothing is removed.
    //
    // Mirror deletion already happened inside `copy_tree`; only two-way sync
    // needs the explicit pass, and it must not touch files this run copied.
    let mut deleted = report.deleted.len() as u64;
    if failed == 0 && mode == Mode::Sync {
        for a in plan.actions.iter().filter(|a| a.kind.deletes()) {
            cancel.check()?;
            let (target, root): (&dyn Vfs, &str) = match a.kind {
                ActionKind::DeleteAtDst => (dst, &job.dst.path),
                _ => (src, &job.src.path),
            };
            let path = transfer::join(root, &a.path);
            match target.delete(&path) {
                Ok(_) => deleted += 1,
                // Already gone (or copied this run): not a failure.
                Err(Error::NotFound(_)) => {}
                Err(e) => problems.push(format!("delete {}: {e}", a.path)),
            }
        }
    } else if failed > 0 {
        problems.push("deletions skipped because some copies failed".into());
    }

    // Only a clean run updates the snapshot; otherwise the next run would not
    // know what it had already handled.
    if failed == 0 && problems.is_empty() {
        job.state = JobState {
            src: snapshot(src, &job.src.path).unwrap_or_default(),
            dst: snapshot_opt(dst, &job.dst.path, true).unwrap_or_default(),
            at: omni_core::paths::now_unix(),
        };
    }

    let ok = failed == 0 && problems.is_empty();
    let message = if ok {
        let mut m = format!("{copied} copied");
        if deleted > 0 {
            m.push_str(&format!(", {deleted} removed"));
        }
        m
    } else {
        problems
            .first()
            .cloned()
            .unwrap_or_else(|| format!("{failed} file(s) failed"))
    };

    let rec = RunRecord {
        at: omni_core::paths::now_unix(),
        ok,
        message,
        files_copied: copied,
        files_skipped: report.stats.files_skipped,
        files_failed: failed,
        bytes,
        duration_ms: started.elapsed().as_millis() as u64,
    };
    job.record(rec.clone());
    Ok(rec)
}

/// Fail early with a clear message when a job points at something missing.
pub fn check_endpoints(job: &SyncJob, src: &dyn Vfs, dst: &dyn Vfs) -> Result<()> {
    if !job.src.path.is_empty() {
        src.stat(&job.src.path)
            .map_err(|e| Error::NotFound(format!("source {}: {e}", job.src.display())))?;
    }
    if job.mode == "sync" && !job.dst.path.is_empty() {
        // Two-way needs both sides to exist; one-way creates the destination.
        if let Err(e) = dst.stat(&job.dst.path) {
            return Err(Error::NotFound(format!(
                "destination {}: {e}",
                job.dst.display()
            )));
        }
    }
    Ok(())
}

/// Convenience: run a job by value and return the record.
pub fn run_once(job: &mut SyncJob, src: &dyn Vfs, dst: &dyn Vfs) -> Result<RunRecord> {
    check_endpoints(job, src, dst)?;
    run(job, src, dst, &Cancel::new())
}

/// The endpoints of a job, for logging.
pub fn endpoints(job: &SyncJob) -> (Endpoint, Endpoint) {
    (job.src.clone(), job.dst.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use omni_vfs::MemoryProvider;
    use std::io::Cursor;

    fn mem(id: &str) -> MemoryProvider {
        MemoryProvider::new(id)
    }

    fn put(v: &MemoryProvider, path: &str, data: &[u8]) {
        v.write(path, &mut Cursor::new(data.to_vec()), data.len() as u64, &Cancel::new())
            .unwrap();
    }

    fn job(mode: &str) -> SyncJob {
        SyncJob::new(
            "j",
            Endpoint::new("src", "data"),
            Endpoint::new("dst", "backup"),
            mode,
        )
    }

    #[test]
    fn dry_run_lists_new_files_only() {
        let a = mem("a");
        let b = mem("b");
        put(&a, "data/one.txt", b"1");
        put(&a, "data/two.txt", b"22");
        let plan = dry_run(&job("copy"), &a, &b).unwrap();
        assert_eq!(plan.actions.len(), 2);
        assert!(plan.actions.iter().all(|x| x.kind == ActionKind::CopySrcToDst));
        assert_eq!(plan.bytes, 3);
        assert_eq!(plan.to_delete, 0);
    }

    #[test]
    fn copy_does_not_delete_extras() {
        let a = mem("a");
        let b = mem("b");
        put(&a, "data/one.txt", b"1");
        put(&b, "backup/extra.txt", b"x");
        let mut j = job("copy");
        run(&mut j, &a, &b, &Cancel::new()).unwrap();
        assert!(b.stat("backup/extra.txt").is_ok(), "copy must not delete");
        assert!(b.stat("backup/one.txt").is_ok());
    }

    #[test]
    fn mirror_deletes_extras() {
        let a = mem("a");
        let b = mem("b");
        put(&a, "data/one.txt", b"1");
        put(&b, "backup/extra.txt", b"x");
        let mut j = job("mirror");
        let rec = run(&mut j, &a, &b, &Cancel::new()).unwrap();
        assert!(rec.ok, "{}", rec.message);
        assert!(b.stat("backup/extra.txt").is_err(), "mirror must delete extras");
        assert!(b.stat("backup/one.txt").is_ok());
    }

    #[test]
    fn exclude_patterns_are_honoured_end_to_end() {
        let a = mem("a");
        let b = mem("b");
        put(&a, "data/keep.txt", b"k");
        put(&a, "data/drop.tmp", b"d");
        let mut j = job("mirror");
        j.exclude = vec!["*.tmp".into()];
        run(&mut j, &a, &b, &Cancel::new()).unwrap();
        assert!(b.stat("backup/keep.txt").is_ok());
        assert!(b.stat("backup/drop.tmp").is_err());
    }

    #[test]
    fn two_way_copies_new_files_both_ways() {
        let a = mem("a");
        let b = mem("b");
        put(&a, "data/from-src.txt", b"s");
        put(&b, "backup/from-dst.txt", b"d");
        let mut j = job("sync");
        // Seed the snapshot so neither side looks deleted.
        j.state.src.insert("from-src.txt".into(), (1, 0));
        j.state.dst.insert("from-dst.txt".into(), (1, 0));
        let rec = run(&mut j, &a, &b, &Cancel::new()).unwrap();
        assert!(rec.ok, "{}", rec.message);
        assert!(b.stat("backup/from-src.txt").is_ok());
        assert!(a.stat("data/from-dst.txt").is_ok());
    }

    #[test]
    fn a_delete_on_one_side_propagates_in_two_way_mode() {
        let a = mem("a");
        let b = mem("b");
        a.create_dir("data").unwrap();
        // Last run both sides had the file; now it is gone from the source.
        put(&b, "backup/gone.txt", b"x");
        put(&b, "backup/stays.txt", b"y");
        let mut j = job("sync");
        j.state.src.insert("gone.txt".into(), (1, 0));
        j.state.src.insert("stays.txt".into(), (1, 0));
        put(&a, "data/stays.txt", b"y");
        j.state.dst.insert("stays.txt".into(), (1, 0));

        let plan = dry_run(&j, &a, &b).unwrap();
        assert!(
            plan.actions
                .iter()
                .any(|x| x.path == "gone.txt" && x.kind == ActionKind::DeleteAtDst),
            "{:?}",
            plan.actions
        );

        run(&mut j, &a, &b, &Cancel::new()).unwrap();
        assert!(b.stat("backup/gone.txt").is_err(), "deleted file came back");
        assert!(b.stat("backup/stays.txt").is_ok());
    }

    #[test]
    fn a_new_file_is_not_mistaken_for_a_delete() {
        let a = mem("a");
        let b = mem("b");
        a.create_dir("data").unwrap();
        put(&b, "backup/brand-new.txt", b"n");
        let mut j = job("sync");
        // The snapshot is empty, so nothing was ever deleted.
        let plan = dry_run(&j, &a, &b).unwrap();
        assert!(plan.actions.iter().all(|x| !x.kind.deletes()), "{:?}", plan.actions);
        run(&mut j, &a, &b, &Cancel::new()).unwrap();
        assert!(a.stat("data/brand-new.txt").is_ok(), "new file must come back");
    }

    #[test]
    fn deletions_are_skipped_when_a_copy_fails() {
        let a = mem("a");
        let b = mem("b");
        put(&b, "backup/extra.txt", b"x");
        let mut j = job("mirror");
        // The source root does not exist, so every copy fails.
        let rec = run(&mut j, &a, &b, &Cancel::new());
        // Either it errored outright or it reported the failure; either way the
        // destination file must still be there.
        let _ = rec;
        assert!(b.stat("backup/extra.txt").is_ok(), "must not delete on failure");
    }

    #[test]
    fn snapshot_captures_size_and_time() {
        let a = mem("a");
        put(&a, "data/x.txt", b"abcd");
        let snap = snapshot(&a, "data").unwrap();
        assert_eq!(snap.get("x.txt").unwrap().0, 4);
    }

    #[test]
    fn check_endpoints_reports_the_missing_side() {
        let a = mem("a");
        let b = mem("b");
        let mut j = job("sync");
        let err = check_endpoints(&j, &a, &b).unwrap_err();
        assert!(err.to_string().contains("source"), "{err}");
        a.create_dir("data").unwrap();
        b.create_dir("backup").unwrap();
        assert!(check_endpoints(&j, &a, &b).is_ok());
        j.mode = "copy".into();
        b.delete("backup").unwrap();
        assert!(check_endpoints(&j, &a, &b).is_ok(), "one-way creates the destination");
    }

    #[test]
    fn summary_wording() {
        let mut p = DryRun::default();
        assert!(p.summary().contains("nothing to do"));
        p.actions.push(PlannedAction {
            kind: ActionKind::CopySrcToDst,
            path: "a".into(),
            size: 10,
            reason: String::new(),
        });
        p.bytes = 10;
        assert!(p.summary().contains("1 file(s) to copy"));
    }
}
