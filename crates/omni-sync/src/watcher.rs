//! Cheap, portable change detection.
//!
//! A kernel inotify/ReadDirectoryChanges watch is unreliable across cloud
//! backends and impossible over SFTP, so the watcher diffs metadata snapshots on
//! an interval instead. For 100k files a snapshot is a few megabytes and a diff
//! is a `BTreeMap` comparison, which is fast enough to run every few seconds.

use omni_core::Result;
use omni_vfs::Vfs;
use std::collections::BTreeMap;

/// Metadata for one file, everything a diff needs.
pub type Snapshot = BTreeMap<String, (u64, u64)>;

/// What changed between two snapshots.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    /// True when any of the above is non-empty.
    pub any: bool,
}

impl Changes {
    pub fn summary(&self) -> String {
        if !self.any {
            return "no changes".into();
        }
        format!(
            "+{} -{} ~{}",
            self.added.len(),
            self.removed.len(),
            self.modified.len()
        )
    }
}

/// Take a snapshot of one folder tree.
pub fn snapshot(vfs: &dyn Vfs, root: &str) -> Result<Snapshot> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_string()];
    while let Some(dir) = stack.pop() {
        let entries = match vfs.list(&dir) {
            Ok(e) => e,
            Err(_) if dir != root => continue,
            Err(e) => return Err(e),
        };
        for e in entries {
            let rel = omni_vfs::transfer::relative(&e.path, root);
            if e.is_dir {
                stack.push(e.path.clone());
            } else {
                out.insert(rel, (e.size, e.modified));
            }
        }
    }
    Ok(out)
}

/// Compare two snapshots.
pub fn diff(old: &Snapshot, new: &Snapshot) -> Changes {
    let mut c = Changes::default();
    for (path, meta) in new {
        match old.get(path) {
            None => c.added.push(path.clone()),
            Some(prev) if prev != meta => c.modified.push(path.clone()),
            Some(_) => {}
        }
    }
    for path in old.keys() {
        if !new.contains_key(path) {
            c.removed.push(path.clone());
        }
    }
    c.added.sort();
    c.removed.sort();
    c.modified.sort();
    c.any = !(c.added.is_empty() && c.removed.is_empty() && c.modified.is_empty());
    c
}

/// A poller that remembers the last snapshot per watched folder.
#[derive(Debug, Default)]
pub struct Watcher {
    seen: BTreeMap<String, Snapshot>,
}

impl Watcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Poll one key (any stable id, e.g. "backend:path") and return what changed
    /// since the previous poll. The first poll reports everything as added.
    pub fn poll(&mut self, key: &str, vfs: &dyn Vfs, root: &str) -> Result<Changes> {
        let now = snapshot(vfs, root)?;
        let before = self.seen.get(key);
        let changes = match before {
            Some(old) => diff(old, &now),
            None => {
                let empty = Snapshot::new();
                diff(&empty, &now)
            }
        };
        self.seen.insert(key.to_string(), now);
        Ok(changes)
    }

    /// Forget a watched folder (e.g. the job was deleted).
    pub fn forget(&mut self, key: &str) {
        self.seen.remove(key);
    }

    pub fn watched(&self) -> usize {
        self.seen.len()
    }

    /// How many files the last snapshot held.
    pub fn size_of(&self, key: &str) -> usize {
        self.seen.get(key).map(|s| s.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omni_vfs::MemoryProvider;
    use std::io::Cursor;

    fn mem() -> MemoryProvider {
        MemoryProvider::new("w")
    }

    fn put(v: &MemoryProvider, path: &str, data: &[u8]) {
        v.write(path, &mut Cursor::new(data.to_vec()), data.len() as u64, &omni_core::job::Cancel::new())
            .unwrap();
    }

    #[test]
    fn diff_classifies_changes() {
        let mut old = Snapshot::new();
        old.insert("same.txt".into(), (1, 10));
        old.insert("changed.txt".into(), (1, 10));
        old.insert("gone.txt".into(), (1, 10));

        let mut new = Snapshot::new();
        new.insert("same.txt".into(), (1, 10));
        new.insert("changed.txt".into(), (2, 20));
        new.insert("fresh.txt".into(), (5, 30));

        let c = diff(&old, &new);
        assert_eq!(c.added, vec!["fresh.txt"]);
        assert_eq!(c.removed, vec!["gone.txt"]);
        assert_eq!(c.modified, vec!["changed.txt"]);
        assert!(c.any);
        assert!(c.summary().contains("+1"));
    }

    #[test]
    fn identical_snapshots_report_nothing() {
        let mut s = Snapshot::new();
        s.insert("a".into(), (1, 1));
        let c = diff(&s, &s);
        assert!(!c.any);
        assert_eq!(c.summary(), "no changes");
    }

    #[test]
    fn watcher_reports_new_files_once() {
        let v = mem();
        put(&v, "root/a.txt", b"1");
        let mut w = Watcher::new();
        let first = w.poll("k", &v, "root").unwrap();
        assert_eq!(first.added.len(), 1, "the first poll sees everything as new");
        assert_eq!(w.size_of("k"), 1);

        let second = w.poll("k", &v, "root").unwrap();
        assert!(!second.any, "nothing changed");

        put(&v, "root/b.txt", b"2");
        let third = w.poll("k", &v, "root").unwrap();
        assert_eq!(third.added, vec!["b.txt"]);
        assert_eq!(w.watched(), 1);
    }

    #[test]
    fn watcher_sees_deletions_and_edits() {
        let v = mem();
        put(&v, "root/a.txt", b"1");
        put(&v, "root/b.txt", b"1");
        let mut w = Watcher::new();
        w.poll("k", &v, "root").unwrap();
        v.delete("root/a.txt").unwrap();
        put(&v, "root/b.txt", b"12345");
        let c = w.poll("k", &v, "root").unwrap();
        assert_eq!(c.removed, vec!["a.txt"]);
        assert_eq!(c.modified, vec!["b.txt"]);
    }

    #[test]
    fn forget_removes_the_watch() {
        let v = mem();
        put(&v, "root/a.txt", b"1");
        let mut w = Watcher::new();
        w.poll("k", &v, "root").unwrap();
        w.forget("k");
        assert_eq!(w.watched(), 0);
        assert_eq!(w.size_of("k"), 0);
    }

    #[test]
    fn nested_files_are_included() {
        let v = mem();
        put(&v, "root/a/b/c.txt", b"1");
        let snap = snapshot(&v, "root").unwrap();
        assert!(snap.contains_key("a/b/c.txt"));
    }
}
