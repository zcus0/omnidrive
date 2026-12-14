//! Integrity: verify every copy, find corrupt ones, and rebuild what is missing.
//!
//! Hashing is optional and opt-in per pass, because a full hash of a large pool
//! takes hours. Size checking is always on: it catches truncation, which is the
//! failure a failing disk actually produces.

use crate::index::FileIndex;
use crate::pool::Pool;
use crate::Outcome;
use omni_core::job::Cancel;
use omni_core::Result;

/// How thoroughly to check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// Existence and size of every copy. Fast.
    Quick,
    /// Also hash every copy and compare them against each other.
    Full,
}

impl Depth {
    pub fn label(self) -> &'static str {
        match self {
            Depth::Quick => "Sizes only",
            Depth::Full => "Full hash",
        }
    }
    pub const ALL: [Depth; 2] = [Depth::Quick, Depth::Full];
}

/// One problem found.
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    pub path: String,
    pub disk: String,
    pub kind: FaultKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    Missing,
    SizeMismatch { found: u64, expected: u64 },
    /// A copy whose content differs from the agreed hash of the others.
    Corrupt,
}

impl FaultKind {
    pub fn describe(self) -> String {
        match self {
            FaultKind::Missing => "missing".into(),
            FaultKind::SizeMismatch { found, expected } => format!(
                "{} bytes on disk, {} expected",
                found, expected
            ),
            FaultKind::Corrupt => "content does not match the other copies".into(),
        }
    }
}

/// Check every copy without changing anything.
pub fn verify(pool: &mut Pool, depth: Depth, cancel: &Cancel) -> Result<(Outcome, Vec<Fault>)> {
    // What we believed before this pass. A rescan can only see what is there
    // now, so the previously recorded copies are what makes a disappearance
    // visible at all.
    let known = pool.index.clone();
    let idx = FileIndex::scan(pool)?;
    let mut out = Outcome::default();
    let mut faults = Vec::new();

    if let Some(known) = &known {
        for (rel, was) in &known.files {
            cancel.check()?;
            let disk_ids: Vec<String> = pool.disks.iter().map(|d| d.id.clone()).collect();
            for id in &was.copies {
                let Some(disk) = pool.disk(id) else {
                    continue;
                };
                if !disk.is_online() || !disk_ids.contains(id) {
                    continue;
                }
                let still_there = idx
                    .get(rel)
                    .map(|e| e.copies.contains(id))
                    .unwrap_or(false);
                if !still_there {
                    faults.push(Fault {
                        path: rel.clone(),
                        disk: id.clone(),
                        kind: FaultKind::Missing,
                    });
                }
            }
        }
    }

    for (rel, entry) in &idx.files {
        cancel.check()?;
        out.files_checked += 1;
        let want = pool.copies_for(rel, entry.size) as usize;
        let mut readable: Vec<(String, std::path::PathBuf)> = Vec::new();

        for id in &entry.copies {
            let Some(disk) = pool.disk(id) else {
                faults.push(Fault {
                    path: rel.clone(),
                    disk: id.clone(),
                    kind: FaultKind::Missing,
                });
                continue;
            };
            if !disk.is_online() {
                continue;
            }
            let p = pool.file_path(disk, rel);
            match std::fs::metadata(&p) {
                Ok(md) if md.len() == entry.size => readable.push((id.clone(), p)),
                Ok(md) => faults.push(Fault {
                    path: rel.clone(),
                    disk: id.clone(),
                    kind: FaultKind::SizeMismatch {
                        found: md.len(),
                        expected: entry.size,
                    },
                }),
                Err(_) => faults.push(Fault {
                    path: rel.clone(),
                    disk: id.clone(),
                    kind: FaultKind::Missing,
                }),
            }
        }

        if depth == Depth::Full && readable.len() >= 2 {
            // The majority hash wins; it is the copy a silent corruption did not
            // touch.
            let mut hashes: Vec<(String, [u8; 32])> = Vec::new();
            for (id, path) in &readable {
                if let Ok(h) = omni_core::hash::sha256_file(path) {
                    hashes.push((id.clone(), h));
                }
            }
            if let Some(winner) = majority(&hashes) {
                for (id, h) in &hashes {
                    if *h != winner {
                        faults.push(Fault {
                            path: rel.clone(),
                            disk: id.clone(),
                            kind: FaultKind::Corrupt,
                        });
                    }
                }
            }
        }

        if readable.len() < want {
            out.still_degraded.push(rel.clone());
        }
    }

    pool.index = Some(idx);
    Ok((out, faults))
}

fn majority(hashes: &[(String, [u8; 32])]) -> Option<[u8; 32]> {
    let mut best: Option<([u8; 32], usize)> = None;
    for (_, h) in hashes {
        let n = hashes.iter().filter(|(_, x)| x == h).count();
        if best.map(|(_, bn)| n > bn).unwrap_or(true) {
            best = Some((*h, n));
        }
    }
    best.map(|(h, _)| h)
}

/// Repair the pool: delete corrupt copies, then re-replicate to the target count.
pub fn repair(pool: &mut Pool, cancel: &Cancel) -> Result<Outcome> {
    let (mut out, faults) = verify(pool, Depth::Quick, cancel)?;

    // Remove copies that are missing-sized (they would only confuse the
    // replication pass) and corrupt ones.
    let mut disk_removed = 0usize;
    for f in &faults {
        if f.kind == FaultKind::Missing {
            if let Some(idx) = pool.index.as_mut() {
                idx.drop_copy(&f.path, &f.disk);
            }
            disk_removed += 1;
            continue;
        }
        if let Some(disk) = pool.disk(&f.disk) {
            if disk.is_online() {
                let p = pool.file_path(disk, &f.path);
                if std::fs::remove_file(&p).is_ok() {
                    if let Some(idx) = pool.index.as_mut() {
                        idx.drop_copy(&f.path, &f.disk);
                    }
                    disk_removed += 1;
                }
            }
        }
    }
    out.copies_removed = disk_removed as u64;

    // Now rebuild whatever is short.
    let rep = crate::duplicate::replicate(pool, cancel)?;
    out.files_fixed += rep.files_fixed;
    out.copies_made += rep.copies_made;
    out.bytes_moved += rep.bytes_moved;
    out.files_failed += rep.files_failed;
    out.problems.extend(rep.problems);
    out.still_degraded = rep.still_degraded;
    Ok(out)
}

/// Rebuild the index from the disks and persist it into the pool.
pub fn refresh_index(pool: &mut Pool) -> Result<usize> {
    let idx = FileIndex::scan(pool)?;
    let n = idx.len();
    pool.index = Some(idx);
    Ok(n)
}

/// Store a manifest copy in every member so a pool can be recovered by hand.
pub fn write_manifests(pool: &Pool) -> Result<()> {
    for d in pool.disks.iter().filter(|d| d.is_online()) {
        crate::prepare_member(&d.path, pool)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-heal-{tag}-{}", std::process::id()));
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
    fn a_healthy_pool_reports_no_faults() {
        let b = tmp("ok");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"xx");
        plant(&p, 1, "a.txt", b"xx");
        let (out, faults) = verify(&mut p, Depth::Full, &Cancel::new()).unwrap();
        assert_eq!(out.files_checked, 1);
        assert!(faults.is_empty(), "{faults:?}");
        assert!(out.still_degraded.is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_missing_copy_is_detected() {
        let b = tmp("missing");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"xx");
        plant(&p, 1, "a.txt", b"xx");
        // Record both copies, then lose one. A pass with no prior index cannot
        // see a disappearance, which is why the index is seeded here.
        p.index = Some(FileIndex::scan(&p).unwrap());
        std::fs::remove_file(p.file_path(&p.disks[1], "a.txt")).unwrap();

        let (_, faults) = verify(&mut p, Depth::Quick, &Cancel::new()).unwrap();
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].kind, FaultKind::Missing);
        assert_eq!(faults[0].disk, p.disks[1].id);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_truncated_copy_is_a_size_mismatch() {
        let b = tmp("trunc");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"xxxx");
        plant(&p, 1, "a.txt", b"xxxx");
        p.index = Some(FileIndex::scan(&p).unwrap());
        // Truncate one copy, keeping the index's recorded size.
        std::fs::write(p.file_path(&p.disks[1], "a.txt"), b"x").unwrap();
        let (_, faults) = verify(&mut p, Depth::Quick, &Cancel::new()).unwrap();
        assert!(
            faults
                .iter()
                .any(|f| matches!(f.kind, FaultKind::SizeMismatch { found: 1, expected: 4 })),
            "{faults:?}"
        );
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn full_hash_catches_silent_corruption() {
        let b = tmp("corrupt");
        let mut p = make_pool(&b, 3);
        plant(&p, 0, "a.txt", b"good-content");
        plant(&p, 1, "a.txt", b"good-content");
        // Same length, different bytes: only a hash finds this.
        plant(&p, 2, "a.txt", b"good-contenT");
        let (_, faults) = verify(&mut p, Depth::Full, &Cancel::new()).unwrap();
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].kind, FaultKind::Corrupt);
        assert_eq!(faults[0].disk, p.disks[2].id);

        // The quick pass cannot see it, which is the honest trade-off.
        let (_, faults) = verify(&mut p, Depth::Quick, &Cancel::new()).unwrap();
        assert!(faults.is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn repair_removes_the_bad_copy_and_rebuilds_to_target() {
        let b = tmp("repair");
        let mut p = make_pool(&b, 3);
        p.duplication = 2;
        plant(&p, 0, "a.txt", b"data");
        plant(&p, 1, "a.txt", b"data");
        p.index = Some(FileIndex::scan(&p).unwrap());
        // Truncate one copy.
        std::fs::write(p.file_path(&p.disks[1], "a.txt"), b"da").unwrap();

        let out = repair(&mut p, &Cancel::new()).unwrap();
        assert!(out.ok(), "{:?}", out.problems);
        assert!(out.copies_removed >= 1);
        // The file is intact and at the target copy count.
        let idx = FileIndex::scan(&p).unwrap();
        let entry = idx.get("a.txt").unwrap();
        assert_eq!(entry.copies.len(), 2, "{:?}", entry.copies);
        for id in &entry.copies {
            let d = p.disk(id).unwrap();
            assert_eq!(std::fs::read(p.file_path(d, "a.txt")).unwrap(), b"data");
        }
        let _ = std::fs::remove_dir_all(b);
    }

    /// A repair must land on exactly the target copy count, never above it.
    ///
    /// This caught a real bug: replication used the general placement path, which
    /// re-creates the full copy count for a file it thinks is new, so a x2 pool
    /// could end up with three copies. Whether it did depended on which disk the
    /// placement algorithm happened to prefer that run.
    #[test]
    fn repair_never_exceeds_the_target_copy_count() {
        let b = tmp("repair-exact");
        let mut p = make_pool(&b, 3);
        p.duplication = 2;
        plant(&p, 0, "a.txt", b"data");
        plant(&p, 1, "a.txt", b"data");
        p.index = Some(FileIndex::scan(&p).unwrap());
        std::fs::write(p.file_path(&p.disks[1], "a.txt"), b"da").unwrap();

        let _ = repair(&mut p, &Cancel::new()).unwrap();
        let idx = FileIndex::scan(&p).unwrap();
        let copies = idx.get("a.txt").unwrap().copies.len();
        assert_eq!(copies, 2, "target is x2, got {copies} copies");
    }

    #[test]
    fn refresh_index_counts_files() {
        let b = tmp("refresh");
        let mut p = make_pool(&b, 1);
        plant(&p, 0, "a.txt", b"1");
        plant(&p, 0, "b.txt", b"2");
        assert_eq!(refresh_index(&mut p).unwrap(), 2);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn manifests_are_written_to_every_member() {
        let b = tmp("manifests");
        let p = make_pool(&b, 2);
        write_manifests(&p).unwrap();
        for d in &p.disks {
            let m = p.root_of(d).join(omni_core::layout::MANIFEST);
            assert!(m.exists(), "{}", m.display());
        }
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn majority_hash_picks_the_agreeing_copies() {
        let a = [1u8; 32];
        let b2 = [2u8; 32];
        let hashes = vec![
            ("d1".to_string(), a),
            ("d2".to_string(), a),
            ("d3".to_string(), b2),
        ];
        assert_eq!(majority(&hashes), Some(a));
        assert_eq!(majority(&[]), None);
    }
}
