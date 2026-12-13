//! Finding duplicates in three passes, cheapest first.
//!
//! 1. group by size — one number, no reads at all;
//! 2. for groups that survive, hash the first 64 KiB;
//! 3. for what still collides, hash the whole file.
//!
//! On a real tree this reads well under 1% of the bytes a naive full-hash would.

use omni_core::job::Cancel;
use omni_core::Result;
use omni_vfs::Vfs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Files that are byte-identical.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub hash: String,
    pub size: u64,
    pub paths: Vec<String>,
    /// Index into `paths` of the copy to keep.
    pub keep: usize,
}

impl DuplicateGroup {
    /// Bytes freed by deleting every copy but the kept one.
    pub fn reclaimable(&self) -> u64 {
        self.size * (self.paths.len() as u64 - 1)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Duplicates {
    pub groups: Vec<DuplicateGroup>,
    pub files: u64,
    pub reclaimable: u64,
    /// Files too large to hash under the ceiling.
    pub skipped: u64,
}

impl Duplicates {
    pub fn summary(&self) -> String {
        if self.groups.is_empty() {
            return "no duplicates found".into();
        }
        format!(
            "{} groups, {} files, {} reclaimable",
            self.groups.len(),
            self.files,
            omni_core::fmt::bytes(self.reclaimable)
        )
    }
}

/// Which copy to keep when deleting the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepPolicy {
    /// The oldest file (most likely the original).
    Oldest,
    /// The newest file.
    Newest,
    /// The shortest path (most likely the tidy location).
    ShortestPath,
    /// The first in path order, which is at least deterministic.
    First,
}

impl KeepPolicy {
    pub fn label(self) -> &'static str {
        match self {
            KeepPolicy::Oldest => "Oldest",
            KeepPolicy::Newest => "Newest",
            KeepPolicy::ShortestPath => "Shortest path",
            KeepPolicy::First => "First alphabetically",
        }
    }
    pub const ALL: [KeepPolicy; 4] = [
        KeepPolicy::Oldest,
        KeepPolicy::Newest,
        KeepPolicy::ShortestPath,
        KeepPolicy::First,
    ];
}

/// Options for a duplicate hunt.
#[derive(Debug, Clone)]
pub struct DuplicateOptions {
    /// Ignore files smaller than this; they are rarely worth the scan.
    pub min_size: u64,
    /// Do not hash files above this; report them as skipped.
    pub max_size: u64,
    pub keep: KeepPolicy,
    /// Cap the number of groups returned, so the UI stays fast.
    pub max_groups: usize,
}

impl Default for DuplicateOptions {
    fn default() -> Self {
        Self {
            min_size: 1,
            max_size: 4 * 1024 * 1024 * 1024,
            keep: KeepPolicy::Oldest,
            max_groups: 500,
        }
    }
}

/// A file considered during the hunt.
#[derive(Debug, Clone)]
struct Candidate {
    path: String,
    modified: u64,
}

/// Find duplicates under `root`.
pub fn find(
    vfs: &dyn Vfs,
    root: &str,
    opts: &DuplicateOptions,
    cancel: &Cancel,
) -> Result<Duplicates> {
    let mut out = Duplicates::default();

    // Pass 1: collect by size.
    let mut by_size: BTreeMap<u64, Vec<Candidate>> = BTreeMap::new();
    let mut stack = vec![root.to_string()];
    while let Some(dir) = stack.pop() {
        cancel.check()?;
        let entries = match vfs.list(&dir) {
            Ok(e) => e,
            Err(_) if dir != root => continue,
            Err(e) => return Err(e),
        };
        for e in entries {
            if e.is_dir {
                stack.push(e.path.clone());
                continue;
            }
            if e.size < opts.min_size {
                continue;
            }
            by_size.entry(e.size).or_default().push(Candidate {
                path: e.path,
                modified: e.modified,
            });
        }
    }

    // Pass 2: hash the head of every file in a size group with 2+ members.
    let head_len = 64 * 1024u64;
    let mut by_head: BTreeMap<(u64, [u8; 32]), Vec<Candidate>> = BTreeMap::new();
    for (size, group) in by_size.into_iter() {
        if group.len() < 2 {
            continue;
        }
        if size > opts.max_size {
            out.skipped += group.len() as u64;
            continue;
        }
        for c in group {
            cancel.check()?;
            let head = match vfs.read(&c.path, 0, Some(head_len.min(size))) {
                Ok(mut r) => {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    r.read_to_end(&mut buf)?;
                    buf
                }
                Err(_) => continue,
            };
            by_head
                .entry((size, omni_core::hash::sha256_bytes(&head)))
                .or_default()
                .push(c);
        }
    }

    // Pass 3: fully hash whatever still collides.
    for ((size, _head), group) in by_head.into_iter() {
        cancel.check()?;
        if group.len() < 2 {
            continue;
        }
        let mut by_full: BTreeMap<[u8; 32], Vec<Candidate>> = BTreeMap::new();
        for c in group {
            cancel.check()?;
            let hash = match hash_file(vfs, &c.path) {
                Ok(h) => h,
                Err(_) => continue,
            };
            by_full.entry(hash).or_default().push(c);
        }
        for (hash, mut members) in by_full {
            if members.len() < 2 {
                continue;
            }
            members.sort_by(|a, b| a.path.cmp(&b.path));
            let keep = pick_keep(&members, opts.keep);
            out.files += members.len() as u64;
            out.reclaimable += size * (members.len() as u64 - 1);
            out.groups.push(DuplicateGroup {
                hash: omni_core::hash::hex(&hash),
                size,
                paths: members.into_iter().map(|m| m.path).collect(),
                keep,
            });
            if out.groups.len() >= opts.max_groups {
                return Ok(out);
            }
        }
    }

    // Bigger wastes first: that is what the user wants to act on.
    out.groups.sort_by(|a, b| b.reclaimable().cmp(&a.reclaimable()));
    Ok(out)
}

fn hash_file(vfs: &dyn Vfs, path: &str) -> Result<[u8; 32]> {
    let mut r = vfs.read(path, 0, None)?;
    omni_core::hash::sha256_reader(&mut r, |_| Ok(()))
}

fn pick_keep(members: &[Candidate], policy: KeepPolicy) -> usize {
    match policy {
        KeepPolicy::Oldest => members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.modified > 0)
            .min_by_key(|(_, m)| m.modified)
            .map(|(i, _)| i)
            .unwrap_or(0),
        KeepPolicy::Newest => members
            .iter()
            .enumerate()
            .max_by_key(|(_, m)| m.modified)
            .map(|(i, _)| i)
            .unwrap_or(0),
        KeepPolicy::ShortestPath => members
            .iter()
            .enumerate()
            .min_by_key(|(_, m)| (m.path.len(), m.path.clone()))
            .map(|(i, _)| i)
            .unwrap_or(0),
        KeepPolicy::First => 0,
    }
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

    #[test]
    fn identical_files_are_grouped() {
        let v = MemoryProvider::new("m");
        put(&v, "r/a.txt", b"same content");
        put(&v, "r/sub/b.txt", b"same content");
        put(&v, "r/c.txt", b"different");
        let d = find(&v, "r", &DuplicateOptions::default(), &Cancel::new()).unwrap();
        assert_eq!(d.groups.len(), 1);
        assert_eq!(d.groups[0].paths.len(), 2);
        assert_eq!(d.files, 2);
        assert_eq!(d.reclaimable, 12);
    }

    #[test]
    fn same_size_different_content_is_not_a_duplicate() {
        let v = MemoryProvider::new("m");
        put(&v, "r/a.txt", b"AAAAAAAA");
        put(&v, "r/b.txt", b"BBBBBBBB");
        let d = find(&v, "r", &DuplicateOptions::default(), &Cancel::new()).unwrap();
        assert!(d.groups.is_empty(), "{:?}", d.groups);
        assert_eq!(d.reclaimable, 0);
    }

    #[test]
    fn a_file_is_never_its_own_duplicate() {
        let v = MemoryProvider::new("m");
        put(&v, "r/only.txt", b"lonely");
        let d = find(&v, "r", &DuplicateOptions::default(), &Cancel::new()).unwrap();
        assert!(d.groups.is_empty());
    }

    #[test]
    fn three_copies_report_two_reclaimable() {
        let v = MemoryProvider::new("m");
        for n in ["a", "b", "c"] {
            put(&v, &format!("r/{n}.bin"), &[9u8; 100]);
        }
        let d = find(&v, "r", &DuplicateOptions::default(), &Cancel::new()).unwrap();
        assert_eq!(d.groups.len(), 1);
        assert_eq!(d.groups[0].paths.len(), 3);
        assert_eq!(d.reclaimable, 200);
    }

    #[test]
    fn keep_policies_pick_differently() {
        let v = MemoryProvider::new("m");
        put(&v, "r/a.txt", b"dup");
        put(&v, "r/much-longer-path/b.txt", b"dup");

        let first = find(
            &v,
            "r",
            &DuplicateOptions {
                keep: KeepPolicy::First,
                ..Default::default()
            },
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(first.groups[0].keep, 0);

        let shortest = find(
            &v,
            "r",
            &DuplicateOptions {
                keep: KeepPolicy::ShortestPath,
                ..Default::default()
            },
            &Cancel::new(),
        )
        .unwrap();
        let kept = &shortest.groups[0].paths[shortest.groups[0].keep];
        assert_eq!(kept, "r/a.txt", "shortest path should be kept");
    }

    #[test]
    fn min_size_filters_small_files() {
        let v = MemoryProvider::new("m");
        put(&v, "r/a", b"x");
        put(&v, "r/b", b"x");
        let d = find(
            &v,
            "r",
            &DuplicateOptions {
                min_size: 100,
                ..Default::default()
            },
            &Cancel::new(),
        )
        .unwrap();
        assert!(d.groups.is_empty());
    }

    #[test]
    fn oversized_files_are_reported_as_skipped() {
        let v = MemoryProvider::new("m");
        put(&v, "r/a", b"0123456789");
        put(&v, "r/b", b"0123456789");
        let d = find(
            &v,
            "r",
            &DuplicateOptions {
                max_size: 5,
                ..Default::default()
            },
            &Cancel::new(),
        )
        .unwrap();
        assert!(d.groups.is_empty());
        assert_eq!(d.skipped, 2);
    }

    #[test]
    fn groups_are_ordered_by_reclaimable_bytes() {
        let v = MemoryProvider::new("m");
        put(&v, "r/s1", b"tiny");
        put(&v, "r/s2", b"tiny");
        put(&v, "r/b1", &[1u8; 5000]);
        put(&v, "r/b2", &[1u8; 5000]);
        let d = find(&v, "r", &DuplicateOptions::default(), &Cancel::new()).unwrap();
        assert_eq!(d.groups.len(), 2);
        assert!(d.groups[0].size > d.groups[1].size, "biggest waste first");
    }

    #[test]
    fn max_groups_caps_the_result() {
        let v = MemoryProvider::new("m");
        for i in 0..10u8 {
            let data = vec![i; 10];
            put(&v, &format!("r/{i}a"), &data);
            put(&v, &format!("r/{i}b"), &data);
        }
        let d = find(
            &v,
            "r",
            &DuplicateOptions {
                max_groups: 3,
                ..Default::default()
            },
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(d.groups.len(), 3);
    }

    #[test]
    fn cancellation_stops_the_hunt() {
        let v = MemoryProvider::new("m");
        put(&v, "r/a", b"x");
        put(&v, "r/b", b"x");
        let c = Cancel::new();
        c.cancel("stop");
        assert!(find(&v, "r", &DuplicateOptions::default(), &c).is_err());
    }

    #[test]
    fn summary_wording() {
        let d = Duplicates::default();
        assert_eq!(d.summary(), "no duplicates found");
        let d = Duplicates {
            groups: vec![DuplicateGroup {
                hash: "x".into(),
                size: 100,
                paths: vec!["a".into(), "b".into()],
                keep: 0,
            }],
            files: 2,
            reclaimable: 100,
            skipped: 0,
        };
        assert!(d.summary().contains("1 groups"));
    }
}
