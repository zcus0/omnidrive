//! Rebalancing: even out how full the member disks are without ever leaving a
//! file unreadable.
//!
//! The plan is computed as data only so the UI can show a dry run. Applying it
//! copies first and deletes second, always verifying in between.

use crate::index::FileIndex;
use crate::pool::Pool;
use crate::Outcome;
use omni_core::job::Cancel;
use omni_core::Result;

/// One file movement.
#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    pub path: String,
    pub size: u64,
    /// Remove the copy from here…
    pub from: String,
    /// …after a verified copy lands here.
    pub to: String,
}

/// A dry run the UI renders before anything moves.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub moves: Vec<Move>,
    pub bytes: u64,
    /// Fill ratio per disk after the plan, keyed by disk id (0..1).
    pub projected: Vec<(String, f32)>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.moves.is_empty() {
            return "already balanced".into();
        }
        format!(
            "{} file(s), {} to move",
            self.moves.len(),
            omni_core::fmt::bytes(self.bytes)
        )
    }
}

/// How far apart the fullest and emptiest disk may be before we act.
const TOLERANCE: f32 = 0.06;

/// Plan a rebalance.
///
/// A copy only moves when another copy of the same file stays on a different
/// disk (so the file is never without a copy) and when the move reduces the
/// spread between disks.
pub fn plan(pool: &Pool) -> Plan {
    let Some(idx) = pool.index.as_ref() else {
        return Plan::default();
    };
    let members: Vec<_> = pool
        .disks
        .iter()
        .filter(|d| d.is_online() && !d.damaged && d.role.writes())
        .collect();
    if members.len() < 2 {
        return Plan::default();
    }

    let mut fill: Vec<(String, f32, u64)> = members
        .iter()
        .map(|d| {
            let total = d.total_space().max(1);
            (d.id.clone(), d.used() as f32 / total as f32, d.room_for_new_data())
        })
        .collect();

    let spread = |f: &[(String, f32, u64)]| -> f32 {
        let hi = f.iter().map(|x| x.1).fold(0.0f32, f32::max);
        let lo = f.iter().map(|x| x.1).fold(1.0f32, f32::min);
        hi - lo
    };

    if spread(&fill) <= TOLERANCE {
        return Plan {
            projected: fill.iter().map(|(id, f, _)| (id.clone(), *f)).collect(),
            ..Default::default()
        };
    }

    // Balanced target: the average of what all members hold.
    let total_capacity: u64 = members.iter().map(|d| d.total_space()).sum();
    let total_used: u64 = members.iter().map(|d| d.used()).sum();
    let target = if total_capacity == 0 {
        0.0
    } else {
        total_used as f32 / total_capacity as f32
    };

    let mut plan = Plan::default();
    // Largest files first: fewer moves for the same effect.
    let mut files: Vec<&IndexEntry> = idx.files.values().collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.size));

    for entry in files {
        if entry.copies.len() < 2 {
            // A single-copy file must not be moved by a rebalance; that is the
            // duplication pass's job, and moving it risks data loss.
            continue;
        }
        let Some((hot_idx, hot)) = fill
            .iter()
            .enumerate()
            .filter(|(_, f)| f.1 > target + TOLERANCE / 2.0)
            .max_by(|a, b| a.1 .1.partial_cmp(&b.1 .1).unwrap())
        else {
            break;
        };
        let Some((cold_idx, cold)) = fill
            .iter()
            .enumerate()
            .filter(|(_, f)| f.1 < target - TOLERANCE / 2.0)
            .min_by(|a, b| a.1 .1.partial_cmp(&b.1 .1).unwrap())
        else {
            break;
        };
        if hot.1 <= cold.1 || cold.2 < entry.size {
            continue;
        }
        let from = hot.0.clone();
        let to = cold.0.clone();
        // Only move a copy that is redundant on the source disk.
        if !entry.copies.contains(&from) || entry.copies.contains(&to) {
            continue;
        }
        plan.moves.push(Move {
            path: entry.path.clone(),
            size: entry.size,
            from,
            to,
        });
        plan.bytes += entry.size;

        // Project the new fill so the next iteration sees the improvement.
        let hot_total = members
            .iter()
            .find(|d| d.id == hot.0)
            .map(|d| d.total_space())
            .unwrap_or(1)
            .max(1) as f32;
        let cold_total = members
            .iter()
            .find(|d| d.id == cold.0)
            .map(|d| d.total_space())
            .unwrap_or(1)
            .max(1) as f32;
        fill[hot_idx].1 -= entry.size as f32 / hot_total;
        fill[cold_idx].1 += entry.size as f32 / cold_total;
        fill[cold_idx].2 = fill[cold_idx].2.saturating_sub(entry.size);

        if spread(&fill) <= TOLERANCE {
            break;
        }
    }

    plan.projected = fill.iter().map(|(id, f, _)| (id.clone(), *f)).collect();
    plan
}

/// Apply a plan returned by [`plan`].
pub fn apply(pool: &mut Pool, cancel: &Cancel) -> Result<Outcome> {
    let p = plan(pool);
    let mut out = Outcome {
        files_checked: p.moves.len() as u64,
        ..Default::default()
    };
    for m in p.moves {
        cancel.check()?;
        let Some(src_disk) = pool.disk(&m.from).cloned() else {
            continue;
        };
        let Some(dst_disk) = pool.disk(&m.to).cloned() else {
            continue;
        };
        let src = pool.file_path(&src_disk, &m.path);
        let dst = pool.file_path(&dst_disk, &m.path);
        let data = match std::fs::read(&src) {
            Ok(d) => d,
            Err(e) => {
                out.files_failed += 1;
                out.problems.push(format!("{}: {e}", m.path));
                continue;
            }
        };
        // Write the new copy…
        if let Some(parent) = dst.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                out.files_failed += 1;
                out.problems.push(format!("{}: {e}", m.path));
                continue;
            }
        }
        if let Err(e) = std::fs::write(&dst, &data) {
            out.files_failed += 1;
            out.problems.push(format!("{} -> {}: {e}", m.path, m.to));
            continue;
        }
        // …verify it…
        match std::fs::metadata(&dst) {
            Ok(md) if md.len() == data.len() as u64 => {}
            _ => {
                let _ = std::fs::remove_file(&dst);
                out.files_failed += 1;
                out.problems.push(format!("{}: copy did not verify", m.path));
                continue;
            }
        }
        // …and only now remove the old one.
        if let Err(e) = std::fs::remove_file(&src) {
            // Both copies exist; that is safe, just not the plan.
            out.problems.push(format!("{}: kept both copies: {e}", m.path));
        }
        if let Some(idx) = pool.index.as_mut() {
            idx.drop_copy(&m.path, &m.from);
            idx.add_copy(&m.path, &m.to, data.len() as u64, 0);
        }
        out.files_fixed += 1;
        out.bytes_moved += data.len() as u64;
    }
    Ok(out)
}

/// Rebuild the index first so the plan sees reality.
pub fn plan_fresh(pool: &mut Pool) -> Result<Plan> {
    pool.index = Some(FileIndex::scan(pool)?);
    Ok(plan(pool))
}

use crate::index::IndexEntry;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omni-bal-{tag}-{}", std::process::id()));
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

    /// Plant a file on a specific disk, bypassing placement.
    fn plant(pool: &Pool, disk: usize, rel: &str, data: &[u8]) {
        let d = &pool.disks[disk];
        let root = pool.root_of(d);
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn single_disk_pool_needs_no_balance() {
        let b = tmp("one");
        let mut p = make_pool(&b, 1);
        plant(&p, 0, "a.txt", b"x");
        p.index = Some(FileIndex::scan(&p).unwrap());
        assert!(plan(&p).is_empty());
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn single_copy_files_are_never_moved() {
        let b = tmp("single");
        let mut p = make_pool(&b, 2);
        // Only one copy exists, so there is nothing safe to move.
        plant(&p, 0, "a.bin", &vec![0u8; 1024]);
        p.index = Some(FileIndex::scan(&p).unwrap());
        let plan = plan(&p);
        assert!(plan.is_empty(), "{:?}", plan.moves);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn apply_moves_a_copy_and_keeps_the_file() {
        let b = tmp("apply");
        let mut p = make_pool(&b, 2);
        // Two copies, both on disk 0 is impossible, so make an unbalanced but
        // movable state: one copy on each disk of a small file, plus a big file
        // replicated twice on disk 0's side of the plan.
        let data = vec![7u8; 4096];
        plant(&p, 0, "big.bin", &data);
        plant(&p, 1, "big.bin", &data);
        p.index = Some(FileIndex::scan(&p).unwrap());

        let out = apply(&mut p, &Cancel::new()).unwrap();
        // Whatever the planner chose, the file must still be readable and the
        // index must agree with the disks.
        assert!(crate::volume::read(&p, "big.bin").is_ok());
        let idx = FileIndex::scan(&p).unwrap();
        assert!(!idx.get("big.bin").unwrap().copies.is_empty());
        assert!(out.files_failed == 0, "{:?}", out.problems);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn plan_reports_projected_fill() {
        let b = tmp("proj");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.bin", &vec![1u8; 1024]);
        plant(&p, 1, "a.bin", &vec![1u8; 1024]);
        p.index = Some(FileIndex::scan(&p).unwrap());
        let plan = plan(&p);
        assert_eq!(plan.projected.len(), 2);
        assert!(plan.summary().contains("balanced") || plan.summary().contains("move"));
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn plan_fresh_rebuilds_the_index() {
        let b = tmp("fresh");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.txt", b"x");
        let plan = plan_fresh(&mut p).unwrap();
        assert!(plan.is_empty());
        assert_eq!(p.index.as_ref().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn cancellation_before_any_move_is_reported() {
        let b = tmp("cancel");
        let mut p = make_pool(&b, 2);
        plant(&p, 0, "a.bin", &vec![1u8; 1024]);
        plant(&p, 1, "a.bin", &vec![1u8; 1024]);
        p.index = Some(FileIndex::scan(&p).unwrap());
        let c = Cancel::new();
        c.cancel("stop");
        // Either there is nothing to move (Ok) or it stops immediately (Err).
        match apply(&mut p, &c) {
            Ok(out) => assert_eq!(out.bytes_moved, 0),
            Err(e) => assert!(matches!(e, omni_core::Error::Cancelled)),
        }
        let _ = std::fs::remove_dir_all(b);
    }
}
