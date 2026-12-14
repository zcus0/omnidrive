//! Duplication: bring every file back to its target copy count.
//!
//! A copy is only counted once it has been written *and* size-checked, and the
//! index is updated only after that. If a disk is pulled mid-run the pass stops
//! cleanly and reports what it could not finish.

use crate::index::FileIndex;
use crate::pool::Pool;
use crate::Outcome;
use omni_core::job::Cancel;
use omni_core::Result;

/// One file that needs more copies, and where they should go.
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateWork {
    pub path: String,
    pub size: u64,
    pub have: Vec<String>,
    /// Target disks, in preference order.
    pub need: Vec<String>,
}

/// Plan a duplication pass without touching anything.
pub fn plan(pool: &Pool) -> Vec<DuplicateWork> {
    let Some(idx) = pool.index.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (rel, entry) in &idx.files {
        let want = pool.copies_for(rel, entry.size) as usize;
        let have: Vec<String> = entry
            .copies
            .iter()
            .filter(|id| pool.disk(id).map(|d| d.is_online()).unwrap_or(false))
            .cloned()
            .collect();
        if have.len() >= want {
            continue;
        }
        // Never plan a second copy onto a disk that already has one.
        let need: Vec<String> = pool
            .candidates(rel, entry.size)
            .into_iter()
            .filter(|d| !have.contains(&d.id))
            .take(want - have.len())
            .map(|d| d.id.clone())
            .collect();
        if need.is_empty() {
            continue;
        }
        out.push(DuplicateWork {
            path: rel.clone(),
            size: entry.size,
            have,
            need,
        });
    }
    // Smallest first: quick wins, and it keeps the pass responsive.
    out.sort_by_key(|w| w.size);
    out
}

/// Run a duplication pass.
pub fn replicate(pool: &mut Pool, cancel: &Cancel) -> Result<Outcome> {
    let work = plan(pool);
    let mut out = Outcome {
        files_checked: work.len() as u64,
        ..Default::default()
    };
    if work.is_empty() {
        return Ok(out);
    }

    for item in work {
        cancel.check()?;
        // A source copy must exist and read; otherwise skip to repair later.
        let Some(source) = item.have.first().cloned() else {
            out.still_degraded.push(item.path.clone());
            continue;
        };
        let Some(sd) = pool.disk(&source) else {
            out.still_degraded.push(item.path.clone());
            continue;
        };
        let src_path = pool.file_path(sd, &item.path);
        let data = match std::fs::read(&src_path) {
            Ok(d) => d,
            Err(e) => {
                out.files_failed += 1;
                out.problems
                    .push(format!("{}: cannot read the surviving copy: {e}", item.path));
                out.still_degraded.push(item.path.clone());
                continue;
            }
        };

        let mut made = 0;
        for target in &item.need {
            cancel.check()?;
            let Some(td) = pool.disk(target).cloned() else {
                continue;
            };
            // Write only to the disk that is missing a copy. Using the general
            // placement path here would re-create the full copy count and can
            // leave the pool with more copies than it asked for.
            match crate::volume::write_to_disks(pool, &item.path, &data, std::slice::from_ref(target)) {
                Ok(ids) if ids.contains(target) => {
                    made += 1;
                    out.copies_made += 1;
                    out.bytes_moved += data.len() as u64;
                    let _ = td;
                }
                Ok(_) => {
                    out.files_failed += 1;
                    out.problems.push(format!(
                        "{}: asked for a copy on {target}, got none",
                        item.path
                    ));
                }
                Err(e) => {
                    out.files_failed += 1;
                    out.problems
                        .push(format!("{} -> {target}: {e}", item.path));
                }
            }
        }
        if made > 0 {
            out.files_fixed += 1;
        }
        // Check the result rather than trusting the loop.
        let want = pool.copies_for(&item.path, item.size) as usize;
        let now = pool
            .index
            .as_ref()
            .and_then(|i| i.get(&item.path))
            .map(|e| e.copies.len())
            .unwrap_or(0);
        if now < want {
            out.still_degraded.push(item.path.clone());
        }
    }
    Ok(out)
}

/// Rebuild the index and return how many files are short of their target.
pub fn count_degraded(pool: &mut Pool) -> Result<usize> {
    let idx = FileIndex::scan(pool)?;
    let n = idx.degraded(pool).len();
    pool.index = Some(idx);
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-dup-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_pool(base: &std::path::Path, n: usize) -> Pool {
        let mut p = Pool::new("p");
        for i in 0..n {
            let d = base.join(format!("d{i}"));
            std::fs::create_dir_all(&d).unwrap();
            p.add_disk(&format!("D{i}"), &d).unwrap();
        }
        p.index = Some(FileIndex::new());
        p
    }

    #[test]
    fn plan_is_empty_when_everything_is_safe() {
        let b = tmp("plan-empty");
        let mut p = make_pool(&b, 2);
        crate::volume::write_bytes(&mut p, "a.txt", b"x").unwrap();
        assert!(plan(&p).is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn plan_names_the_disks_that_need_a_copy() {
        let b = tmp("plan");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        // Write only one copy by hand, then index it.
        let d0 = p.disks[0].clone();
        let root = p.root_of(&d0);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"x").unwrap();
        p.index = Some(FileIndex::scan(&p).unwrap());

        let work = plan(&p);
        assert_eq!(work.len(), 1);
        assert_eq!(work[0].path, "a.txt");
        assert_eq!(work[0].have, vec![d0.id.clone()]);
        assert_eq!(work[0].need, vec![p.disks[1].id.clone()]);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn replicate_restores_the_target_copy_count() {
        let b = tmp("go");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        let d0 = p.disks[0].clone();
        let root = p.root_of(&d0);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"precious").unwrap();
        p.index = Some(FileIndex::scan(&p).unwrap());

        let out = replicate(&mut p, &Cancel::new()).unwrap();
        assert_eq!(out.files_fixed, 1);
        assert!(out.copies_made >= 1);
        assert!(out.ok(), "{:?}", out.problems);

        let entry = p.index.as_ref().unwrap().get("a.txt").unwrap().clone();
        assert_eq!(entry.copies.len(), 2);
        for id in &entry.copies {
            let d = p.disk(id).unwrap();
            assert_eq!(std::fs::read(p.file_path(d, "a.txt")).unwrap(), b"precious");
        }
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn replicate_skips_files_whose_only_copy_is_gone() {
        let b = tmp("gone");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        let d0 = p.disks[0].clone();
        let root = p.root_of(&d0);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"x").unwrap();
        p.index = Some(FileIndex::scan(&p).unwrap());
        std::fs::remove_file(root.join("a.txt")).unwrap();

        let out = replicate(&mut p, &Cancel::new()).unwrap();
        assert_eq!(out.copies_made, 0);
        assert!(!out.still_degraded.is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn cancellation_stops_the_pass() {
        let b = tmp("cancel");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        let d0 = p.disks[0].clone();
        let root = p.root_of(&d0);
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..5 {
            std::fs::write(root.join(format!("f{i}.bin")), b"x").unwrap();
        }
        p.index = Some(FileIndex::scan(&p).unwrap());
        let c = Cancel::new();
        c.cancel("stop");
        assert!(replicate(&mut p, &c).is_err());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn count_degraded_rebuilds_first() {
        let b = tmp("count");
        let mut p = make_pool(&b, 2);
        p.duplication = 2;
        // Both members get a copy, so nothing is degraded.
        crate::volume::write_bytes(&mut p, "a.txt", b"x").unwrap();
        assert_eq!(count_degraded(&mut p).unwrap(), 0);

        // Lose one copy and the count reflects it.
        let d0 = p.disks[0].clone();
        std::fs::remove_file(p.file_path(&d0, "a.txt")).unwrap();
        assert_eq!(count_degraded(&mut p).unwrap(), 1);
        let _ = std::fs::remove_dir_all(b);
    }
}
