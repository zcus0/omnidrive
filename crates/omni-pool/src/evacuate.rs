//! Evacuation: get the only copy of every file off a failing disk.
//!
//! Order is non-negotiable: copy, verify, then delete from the source. A pulled
//! disk or a cancel mid-pass leaves the source untouched for the files not yet
//! moved, so nothing is lost.

use crate::index::FileIndex;
use crate::pool::Pool;
use crate::Outcome;
use omni_core::job::Cancel;
use omni_core::Result;

/// One file that lives only on the failing disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Rescue {
    pub path: String,
    pub size: u64,
    /// Where the new copy should go, or `None` when no healthy disk has room.
    /// A file with no destination is the most urgent thing a pool can report,
    /// so it is kept in the plan rather than quietly dropped.
    pub to: Option<String>,
}

/// Plan an evacuation without moving anything.
pub fn plan(pool: &mut Pool, disk_id: &str) -> Result<Vec<Rescue>> {
    let Some(disk) = pool.disk(disk_id) else {
        return Err(omni_core::Error::NotFound(format!("disk '{disk_id}'")));
    };
    if !disk.is_online() {
        return Ok(Vec::new());
    }
    let idx = FileIndex::scan(pool)?;

    let mut out = Vec::new();
    // Only files whose *sole* copy is on this disk are urgent; anything with a
    // second copy is already safe and the duplication pass can handle it.
    for entry in idx.files.values() {
        let reachable: Vec<&String> = entry
            .copies
            .iter()
            .filter(|id| {
                pool.disk(id)
                    .map(|d| d.is_online() && !d.damaged && *id != disk_id)
                    .unwrap_or(false)
            })
            .collect();
        if !entry.copies.contains(&disk_id.to_string()) || !reachable.is_empty() {
            continue;
        }
        let to = pool
            .candidates(&entry.path, entry.size)
            .into_iter()
            .find(|d| d.id != disk_id)
            .map(|d| d.id.clone());
        out.push(Rescue {
            path: entry.path.clone(),
            size: entry.size,
            to,
        });
    }
    // Files with nowhere to go first: they need the user's attention most.
    out.sort_by(|a, b| {
        a.to
            .is_none()
            .cmp(&b.to.is_none())
            .reverse()
            .then_with(|| b.size.cmp(&a.size))
    });
    pool.index = Some(idx);
    Ok(out)
}

/// Move every single-copy file off `disk_id`.
///
/// Files that cannot be placed anywhere (all other disks full) are reported in
/// `still_degraded` and left in place — the caller decides what to tell the user.
pub fn evacuate(pool: &mut Pool, disk_id: &str, cancel: &Cancel) -> Result<Outcome> {
    let rescues = plan(pool, disk_id)?;
    let mut out = Outcome {
        files_checked: rescues.len() as u64,
        ..Default::default()
    };
    if rescues.is_empty() {
        return Ok(out);
    }
    let Some(src_disk) = pool.disk(disk_id).cloned() else {
        return Err(omni_core::Error::NotFound(format!("disk '{disk_id}'")));
    };

    for r in rescues {
        cancel.check()?;
        let Some(target_disk) = r.to.clone() else {
            out.files_failed += 1;
            out.still_degraded.push(r.path.clone());
            out.problems.push(format!(
                "{}: no healthy member has room for the {} copy — free space or add a disk",
                r.path,
                omni_core::fmt::bytes(r.size)
            ));
            continue;
        };
        let src = pool.file_path(&src_disk, &r.path);
        let _ = &target_disk;
        let data = match std::fs::read(&src) {
            Ok(d) => d,
            Err(e) => {
                out.files_failed += 1;
                out.problems
                    .push(format!("{}: unreadable on the failing disk: {e}", r.path));
                out.still_degraded.push(r.path.clone());
                continue;
            }
        };
        // Write a fresh copy through the normal path so rules and the index stay
        // consistent, with the failing disk excluded.
        let mut excluded = pool.rules.clone();
        excluded.placement.push(
            crate::rules::PlacementRule::new("**").exclude(&[disk_id]),
        );
        let saved = std::mem::replace(&mut pool.rules, excluded);
        let result = crate::volume::write_bytes(pool, &r.path, &data);
        pool.rules = saved;

        match result {
            Ok(ids) if !ids.is_empty() && !ids.contains(&disk_id.to_string()) => {
                // Verify the new copy before removing the original.
                let ok = ids.iter().all(|id| {
                    pool.disk(id)
                        .map(|d| {
                            std::fs::read(pool.file_path(d, &r.path))
                                .map(|b| b == data)
                                .unwrap_or(false)
                        })
                        .unwrap_or(false)
                });
                if !ok {
                    out.files_failed += 1;
                    out.problems
                        .push(format!("{}: new copy did not verify", r.path));
                    out.still_degraded.push(r.path.clone());
                    continue;
                }
                match std::fs::remove_file(&src) {
                    Ok(_) => {
                        out.files_fixed += 1;
                        out.copies_made += ids.len() as u64;
                        out.bytes_moved += data.len() as u64;
                        if let Some(idx) = pool.index.as_mut() {
                            idx.drop_copy(&r.path, disk_id);
                        }
                    }
                    Err(e) => {
                        // Both copies exist: safe, just untidy.
                        out.files_fixed += 1;
                        out.problems
                            .push(format!("{}: kept the original too: {e}", r.path));
                    }
                }
            }
            Ok(_) => {
                out.files_failed += 1;
                out.still_degraded.push(r.path.clone());
                out.problems.push(format!(
                    "{}: no healthy disk with room accepted the copy",
                    r.path
                ));
            }
            Err(e) => {
                out.files_failed += 1;
                out.still_degraded.push(r.path.clone());
                out.problems.push(format!("{}: {e}", r.path));
            }
        }
    }

    // Only mark the disk evacuated if nothing is left needing rescue.
    if out.still_degraded.is_empty() {
        if let Some(d) = pool.disk_mut(disk_id) {
            d.damaged = true;
            d.offline = false;
        }
    }
    Ok(out)
}

/// Mark a disk as failing without evacuating, so placement stops using it.
pub fn mark_failing(pool: &mut Pool, disk_id: &str) -> Result<()> {
    let d = pool
        .disk_mut(disk_id)
        .ok_or_else(|| omni_core::Error::NotFound(format!("disk '{disk_id}'")))?;
    d.damaged = true;
    Ok(())
}

/// Take a disk out of the pool, moving its unique files elsewhere first.
pub fn remove_member(pool: &mut Pool, disk_id: &str, cancel: &Cancel) -> Result<Outcome> {
    let out = evacuate(pool, disk_id, cancel)?;
    if out.still_degraded.is_empty() {
        pool.remove_disk(disk_id)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-evac-{tag}-{}", std::process::id()));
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

    fn plant(pool: &Pool, disk: usize, rel: &str, data: &[u8]) {
        let d = &pool.disks[disk];
        let root = pool.root_of(d);
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn plan_finds_files_with_a_single_copy_on_the_failing_disk() {
        let b = tmp("plan");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "only-here.bin", b"precious");
        plant(&p, 0, "safe.bin", b"x");
        plant(&p, 1, "safe.bin", b"x");
        let first = p.disks[0].id.clone();
        let rescues = plan(&mut p, &first).unwrap();
        assert_eq!(rescues.len(), 1);
        assert_eq!(rescues[0].path, "only-here.bin");
        assert_eq!(rescues[0].to, Some(p.disks[1].id.clone()));
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn evacuation_moves_the_file_and_verifies_it() {
        let b = tmp("move");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "only.bin", b"precious");
        p.index = Some(FileIndex::scan(&p).unwrap());
        let bad = p.disks[0].id.clone();
        let good = p.disks[1].id.clone();

        let out = evacuate(&mut p, &bad, &Cancel::new()).unwrap();
        assert_eq!(out.files_fixed, 1);
        assert!(out.ok(), "{:?}", out.problems);
        // Gone from the failing disk…
        assert!(!p.file_path(&p.disks[0], "only.bin").exists());
        // …and present and correct on the healthy one.
        assert_eq!(
            std::fs::read(p.file_path(&p.disks[1], "only.bin")).unwrap(),
            b"precious"
        );
        // The disk is marked so nothing new lands on it.
        assert!(p.disk(&bad).unwrap().damaged);
        assert!(p.disk(&good).is_some());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_file_is_never_deleted_before_the_copy_verifies() {
        let b = tmp("verify");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "only.bin", b"precious");
        p.index = Some(FileIndex::scan(&p).unwrap());
        // Fill the healthy disk's quota so placement cannot accept the copy.
        p.disks[1].quota_bytes = 1;
        let bad = p.disks[0].id.clone();

        let out = evacuate(&mut p, &bad, &Cancel::new()).unwrap();
        assert_eq!(out.files_fixed, 0);
        assert!(!out.still_degraded.is_empty());
        // The original is still there.
        assert_eq!(
            std::fs::read(p.file_path(&p.disks[0], "only.bin")).unwrap(),
            b"precious"
        );
        // And the disk is NOT marked as evacuated.
        assert!(!p.disk(&bad).unwrap().damaged);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn files_with_a_second_copy_are_left_alone() {
        let b = tmp("safe");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "both.bin", b"x");
        plant(&p, 1, "both.bin", b"x");
        p.index = Some(FileIndex::scan(&p).unwrap());
        let bad = p.disks[0].id.clone();
        let out = evacuate(&mut p, &bad, &Cancel::new()).unwrap();
        assert_eq!(out.files_fixed, 0);
        assert!(out.ok());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn cancellation_leaves_the_source_intact() {
        let b = tmp("cancel");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.bin", b"a");
        plant(&p, 0, "b.bin", b"b");
        p.index = Some(FileIndex::scan(&p).unwrap());
        let bad = p.disks[0].id.clone();
        let c = Cancel::new();
        c.cancel("stop");
        assert!(evacuate(&mut p, &bad, &c).is_err());
        assert!(p.file_path(&p.disks[0], "a.bin").exists());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn removing_a_member_moves_its_files_first() {
        let b = tmp("remove");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "only.bin", b"data");
        p.index = Some(FileIndex::scan(&p).unwrap());
        let bad = p.disks[0].id.clone();
        let out = remove_member(&mut p, &bad, &Cancel::new()).unwrap();
        assert!(out.ok(), "{:?}", out.problems);
        // The disk is gone from the pool but the file survived.
        assert!(p.disk(&bad).is_none());
        assert_eq!(p.disks.len(), 1);
        assert!(crate::volume::read(&p, "only.bin").is_ok());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_member_with_unique_files_is_not_removed() {
        let b = tmp("kept");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "only.bin", b"data");
        p.index = Some(FileIndex::scan(&p).unwrap());
        p.disks[1].quota_bytes = 1; // no room, so evacuation fails
        let bad = p.disks[0].id.clone();
        let out = remove_member(&mut p, &bad, &Cancel::new()).unwrap();
        assert!(!out.ok());
        assert!(p.disk(&bad).is_some(), "the member must stay");
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn unknown_disk_is_an_error() {
        let b = tmp("unknown");
        let mut p = make_pool(&b, 1);
        assert!(plan(&mut p, "nope").is_err());
        let _ = std::fs::remove_dir_all(b);
    }
}
