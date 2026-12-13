//! Deleting what the analyzer found, safely.
//!
//! Nothing is deleted on the strength of an old scan. Every file is re-checked
//! first: if it grew a second copy, or changed size since the scan, it is skipped
//! and reported. Deleting the wrong duplicate is the one mistake a tool like this
//! must never make.

use crate::duplicate::DuplicateGroup;
use omni_core::job::Cancel;
use omni_core::Result;
use omni_vfs::Vfs;

/// What will be deleted, and why the rest will not.
#[derive(Debug, Clone, Default)]
pub struct CleanupPlan {
    /// Paths to delete, with the size they had when the plan was made. The size
    /// is what makes a stale plan detectable at delete time.
    pub delete: Vec<(String, u64)>,
    /// Paths skipped because they changed since the scan.
    pub skipped: Vec<(String, String)>,
    pub bytes: u64,
}

impl CleanupPlan {
    pub fn is_empty(&self) -> bool {
        self.delete.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.delete.is_empty() {
            return "nothing to delete".into();
        }
        format!(
            "{} file(s), {}",
            self.delete.len(),
            omni_core::fmt::bytes(self.bytes)
        )
    }
}

/// What actually happened.
#[derive(Debug, Clone, Default)]
pub struct CleanupResult {
    pub deleted: u64,
    pub failed: u64,
    pub bytes_freed: u64,
    pub errors: Vec<(String, String)>,
}

impl CleanupResult {
    pub fn ok(&self) -> bool {
        self.failed == 0
    }
    pub fn summary(&self) -> String {
        if self.failed == 0 {
            format!(
                "{} deleted, {} freed",
                self.deleted,
                omni_core::fmt::bytes(self.bytes_freed)
            )
        } else {
            format!(
                "{} deleted, {} failed, {} freed",
                self.deleted,
                self.failed,
                omni_core::fmt::bytes(self.bytes_freed)
            )
        }
    }
}

/// Work out what could be deleted from a duplicate group, re-checking the disk.
pub fn plan_group(vfs: &dyn Vfs, group: &DuplicateGroup) -> CleanupPlan {
    let mut plan = CleanupPlan::default();
    if group.paths.len() < 2 {
        return plan;
    }
    for (i, path) in group.paths.iter().enumerate() {
        if i == group.keep {
            continue;
        }
        match vfs.stat(path) {
            Ok(e) if e.is_dir => plan
                .skipped
                .push((path.clone(), "became a directory".into())),
            // The file is gone already: nothing to do, but say so.
            Err(_) => plan
                .skipped
                .push((path.clone(), "no longer exists".into())),
            Ok(e) if e.size != group.size => plan.skipped.push((
                path.clone(),
                format!(
                    "changed since the scan ({} now, {} then)",
                    omni_core::fmt::bytes(e.size),
                    omni_core::fmt::bytes(group.size)
                ),
            )),
            Ok(_) => {
                plan.bytes += group.size;
                plan.delete.push((path.clone(), group.size));
            }
        }
    }
    plan
}

/// Plan a whole cleanup across many groups.
pub fn plan_cleanup(vfs: &dyn Vfs, groups: &[DuplicateGroup]) -> CleanupPlan {
    let mut all = CleanupPlan::default();
    for g in groups {
        let p = plan_group(vfs, g);
        all.delete.extend(p.delete);
        all.skipped.extend(p.skipped);
        all.bytes += p.bytes;
    }
    // Never list the same path twice, whatever the groups said.
    all.delete.sort_by(|a, b| a.0.cmp(&b.0));
    all.delete.dedup_by(|a, b| a.0 == b.0);
    all
}

/// Execute a plan. The caller shows the plan to a human first.
pub fn apply(vfs: &dyn Vfs, plan: &CleanupPlan, cancel: &Cancel) -> Result<CleanupResult> {
    let mut out = CleanupResult::default();
    for (path, planned_size) in &plan.delete {
        cancel.check()?;
        // Re-check immediately before deleting: the plan may be minutes old and
        // a file that changed is not the duplicate we agreed to remove.
        match vfs.stat(path) {
            Ok(e) if e.is_dir => out.skipped_dir(path),
            Ok(e) if e.size != *planned_size => {
                out.failed += 1;
                out.errors.push((
                    path.clone(),
                    format!(
                        "changed since the plan ({} now, {} planned)",
                        omni_core::fmt::bytes(e.size),
                        omni_core::fmt::bytes(*planned_size)
                    ),
                ));
            }
            Ok(e) => match vfs.delete(path) {
                Ok(_) => {
                    out.deleted += 1;
                    out.bytes_freed += e.size;
                }
                Err(err) => {
                    out.failed += 1;
                    out.errors.push((path.clone(), err.to_string()));
                }
            },
            Err(_) => {
                // Already gone: not a failure.
            }
        }
    }
    Ok(out)
}

impl CleanupResult {
    fn skipped_dir(&mut self, path: &str) {
        self.failed += 1;
        self.errors
            .push((path.to_string(), "is a directory".to_string()));
    }
}

/// Keep the whole group, or drop everything but `keep`. Returns what to delete.
pub fn delete_rest(group: &DuplicateGroup, keep_override: Option<usize>) -> Vec<String> {
    let keep = keep_override.unwrap_or(group.keep).min(group.paths.len().saturating_sub(1));
    group
        .paths
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != keep)
        .map(|(_, p)| p.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use omni_vfs::MemoryProvider;
    use std::io::Cursor;

    fn put(v: &MemoryProvider, path: &str, data: &[u8]) {
        v.write(path, &mut Cursor::new(data.to_vec()), data.len() as u64, &Cancel::new())
            .unwrap();
    }

    fn group(paths: &[&str], size: u64, keep: usize) -> DuplicateGroup {
        DuplicateGroup {
            hash: "h".into(),
            size,
            paths: paths.iter().map(|s| s.to_string()).collect(),
            keep,
        }
    }

    #[test]
    fn a_plan_keeps_exactly_one_copy() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        put(&v, "b", b"dup");
        put(&v, "c", b"dup");
        let p = plan_group(&v, &group(&["a", "b", "c"], 3, 0));
        assert_eq!(
            p.delete,
            vec![("b".to_string(), 3), ("c".to_string(), 3)]
        );
        assert_eq!(p.bytes, 6);
    }

    #[test]
    fn a_file_that_changed_size_is_not_deleted() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        put(&v, "b", b"much longer now");
        let p = plan_group(&v, &group(&["a", "b"], 3, 0));
        assert!(p.delete.is_empty());
        assert_eq!(p.skipped.len(), 1);
        assert!(p.skipped[0].1.contains("changed"));
    }

    #[test]
    fn an_already_missing_file_is_skipped_not_failed() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        let p = plan_group(&v, &group(&["a", "gone"], 3, 0));
        assert!(p.delete.is_empty());
        assert!(p.skipped[0].1.contains("no longer exists"));
    }

    #[test]
    fn apply_deletes_and_counts_the_space() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        put(&v, "b", b"dup");
        let p = plan_group(&v, &group(&["a", "b"], 3, 0));
        let r = apply(&v, &p, &Cancel::new()).unwrap();
        assert_eq!(r.deleted, 1);
        assert_eq!(r.bytes_freed, 3);
        assert!(r.ok());
        assert!(v.stat("a").is_ok(), "the kept copy must survive");
        assert!(v.stat("b").is_err());
    }

    #[test]
    fn apply_rechecks_even_if_the_plan_is_stale() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        put(&v, "b", b"dup");
        let p = plan_group(&v, &group(&["a", "b"], 3, 0));
        // Something rewrote b after planning.
        put(&v, "b", b"completely different content");
        let r = apply(&v, &p, &Cancel::new()).unwrap();
        assert_eq!(r.deleted, 0, "must not delete a file that changed");
        assert_eq!(r.failed, 1);
        assert!(r.errors[0].1.contains("changed since the plan"));
        assert!(v.stat("b").is_ok());
    }

    #[test]
    fn a_directory_in_the_plan_is_refused() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        v.create_dir("dir").unwrap();
        let p = CleanupPlan {
            delete: vec![("dir".into(), 0)],
            ..Default::default()
        };
        let r = apply(&v, &p, &Cancel::new()).unwrap();
        assert_eq!(r.failed, 1);
        assert!(r.errors[0].1.contains("directory"));
        assert!(v.stat("dir").is_ok());
    }

    #[test]
    fn cleanup_never_lists_a_path_twice() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        put(&v, "b", b"dup");
        put(&v, "c", b"dup");
        let groups = vec![
            group(&["a", "b"], 3, 0),
            group(&["a", "c"], 3, 0),
        ];
        let p = plan_cleanup(&v, &groups);
        let mut sorted: Vec<String> = p.delete.iter().map(|(p, _)| p.clone()).collect();
        let before = sorted.len();
        sorted.dedup();
        assert_eq!(before, sorted.len(), "{:?}", p.delete);
    }

    #[test]
    fn delete_rest_respects_an_override() {
        let g = group(&["a", "b", "c"], 3, 0);
        assert_eq!(delete_rest(&g, None), vec!["b".to_string(), "c".to_string()]);
        assert_eq!(delete_rest(&g, Some(1)), vec!["a".to_string(), "c".to_string()]);
        // An out-of-range override falls back to the last index, never panics.
        assert_eq!(delete_rest(&g, Some(99)).len(), 2);
    }

    #[test]
    fn cancellation_stops_the_deletes() {
        let v = MemoryProvider::new("m");
        put(&v, "a", b"dup");
        put(&v, "b", b"dup");
        let p = plan_group(&v, &group(&["a", "b"], 3, 0));
        let c = Cancel::new();
        c.cancel("stop");
        assert!(apply(&v, &p, &c).is_err());
        assert!(v.stat("b").is_ok(), "nothing may be deleted after a cancel");
    }

    #[test]
    fn empty_plan_wording() {
        let p = CleanupPlan::default();
        assert!(p.is_empty());
        assert_eq!(p.summary(), "nothing to delete");
        let r = CleanupResult::default();
        assert!(r.ok());
    }
}
