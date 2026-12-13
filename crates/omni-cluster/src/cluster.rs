//! A cluster: several accounts presented as one volume.

use crate::manifest::{FileMapping, Manifest, ManifestStore};
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::{Entry, Vfs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// One account taking part in the cluster.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterMember {
    pub id: String,
    /// The backend id this member reads and writes through.
    pub backend: String,
    /// Labels the member in the UI.
    pub name: String,
    /// Subfolder inside that backend, "" for its root.
    #[serde(default)]
    pub prefix: String,
    /// Relative share of new files. 1 is normal; 2 takes twice as much.
    #[serde(default = "one")]
    pub weight: u32,
    /// Lower numbers are filled first. Members of the same priority are treated
    /// as one pool and balanced by free space.
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub read_only: bool,
}

fn one() -> u32 {
    1
}

impl ClusterMember {
    pub fn new(id: impl Into<String>, backend: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            backend: backend.into(),
            name: name.into(),
            prefix: String::new(),
            weight: 1,
            priority: 0,
            read_only: false,
        }
    }

    /// The path to use inside the backend for a logical path.
    pub fn native(&self, rel: &str) -> String {
        let rel = rel.trim_start_matches('/');
        if self.prefix.is_empty() {
            rel.to_string()
        } else if rel.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{}", self.prefix.trim_end_matches('/'), rel)
        }
    }
}

/// What happened when a file was placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub path: String,
    /// Member ids that received a copy.
    pub members: Vec<String>,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cluster {
    pub id: String,
    pub name: String,
    pub members: Vec<ClusterMember>,
    #[serde(default = "one_u8")]
    pub redundancy: u8,
    /// Salt for the encryption key, when encryption is on. Never the key itself.
    #[serde(default)]
    pub encryption_salt: Option<String>,
    #[serde(default)]
    pub created_unix: u64,
}

fn one_u8() -> u8 {
    1
}

impl Cluster {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: omni_core::paths::unique_id(&name),
            name,
            members: Vec::new(),
            redundancy: 1,
            encryption_salt: None,
            created_unix: omni_core::paths::now_unix(),
        }
    }

    pub fn member(&self, id: &str) -> Option<&ClusterMember> {
        self.members.iter().find(|m| m.id == id)
    }

    pub fn encrypted(&self) -> bool {
        self.encryption_salt.is_some()
    }

    /// Members that may receive new data, in the order they should be filled.
    pub fn writable(&self) -> Vec<&ClusterMember> {
        self.members.iter().filter(|m| !m.read_only).collect()
    }
}

/// The cluster seen as a storage volume.
pub struct ClusterVolume {
    /// Cached so `id()` can hand out a borrow.
    id: String,
    cluster: parking_lot::RwLock<Cluster>,
    backends: BTreeMap<String, Arc<dyn Vfs>>,
    manifest: parking_lot::RwLock<Manifest>,
    store: ManifestStore,
}

impl std::fmt::Debug for ClusterVolume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let c = self.cluster.read();
        f.debug_struct("ClusterVolume")
            .field("id", &c.id)
            .field("members", &c.members.len())
            .finish()
    }
}

impl ClusterVolume {
    /// Build a volume. Every member's backend must already be open.
    pub fn new(
        cluster: Cluster,
        backends: BTreeMap<String, Arc<dyn Vfs>>,
    ) -> Self {
        let store = ManifestStore::for_cluster(&cluster.id);
        let manifest = store.load();
        Self {
            id: cluster.id.clone(),
            cluster: parking_lot::RwLock::new(cluster),
            backends,
            manifest: parking_lot::RwLock::new(manifest),
            store,
        }
    }

    pub fn cluster(&self) -> Cluster {
        self.cluster.read().clone()
    }

    /// Borrow the cluster config mutably (used by recovery and the service).
    pub fn with_cluster<R>(&self, f: impl FnOnce(&mut Cluster) -> R) -> R {
        f(&mut self.cluster.write())
    }

    /// Stat one logical path on one member, without probing anyone else.
    ///
    /// This is how "is the copy still really there?" is answered: the manifest
    /// records intent, this reports fact.
    pub fn member_has(&self, member: &ClusterMember, rel: &str) -> bool {
        let Ok(vfs) = self.backend_of(member) else {
            return false;
        };
        vfs.stat(&member.native(rel)).is_ok()
    }

    pub fn manifest(&self) -> Manifest {
        self.manifest.read().clone()
    }

    fn backend_of(&self, member: &ClusterMember) -> Result<Arc<dyn Vfs>> {
        self.backends
            .get(&member.backend)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("backend '{}'", member.backend)))
    }

    /// Rank members for a new copy: priority tiers first, then weighted fill.
    ///
    /// The score is `used_share / weight`, so a member with weight 2 needs to be
    /// twice as full before another member is preferred. A member with no room
    /// left is never chosen.
    pub fn rank(&self, size: u64) -> Vec<String> {
        let cluster = self.cluster.read();
        let mut scored: Vec<(&ClusterMember, u8, f64)> = Vec::new();
        for m in cluster.members.iter() {
            if m.read_only {
                continue;
            }
            let Ok(vfs) = self.backend_of(m) else {
                continue;
            };
            let free = match vfs.space() {
                Ok(Some(s)) => s.free,
                Ok(None) => u64::MAX,
                Err(_) => continue,
            };
            if free != u64::MAX && free < size {
                continue;
            }
            let total = match vfs.space() {
                Ok(Some(s)) if s.total > 0 => s.total,
                _ => u64::MAX,
            };
            let used_share = if total == u64::MAX || free == u64::MAX {
                // No quota: prefer the member we have written least to.
                let used = self
                    .manifest
                    .read()
                    .files
                    .values()
                    .filter(|f| f.members.iter().any(|x| x == &m.id))
                    .map(|f| f.size)
                    .sum::<u64>();
                used as f64 / 1e12
            } else {
                (total - free) as f64 / total as f64
            };
            let weight = m.weight.max(1) as f64;
            scored.push((m, m.priority, used_share / weight));
        }
        scored.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| a.0.id.cmp(&b.0.id))
        });
        scored.into_iter().map(|(m, _, _)| m.id.clone()).collect()
    }

    /// Write a body, placing it on as many distinct members as configured.
    pub fn put(&self, rel: &str, data: &[u8], cancel: &Cancel) -> Result<Placement> {
        let rel = omni_core::hash::normalize_path(rel)?;
        if rel.is_empty() {
            return Err(Error::Invalid("cannot write to the cluster root".into()));
        }
        let want = {
            let c = self.cluster.read();
            (c.redundancy.clamp(1, 3) as usize).min(c.members.len().max(1))
        };
        let targets: Vec<String> = self.rank(data.len() as u64).into_iter().take(want).collect();
        if targets.is_empty() {
            return Err(Error::Quota(
                "no cluster member has room for this file".into(),
            ));
        }

        let mut written = Vec::new();
        for id in &targets {
            cancel.check()?;
            let member = {
                let c = self.cluster.read();
                c.member(id).cloned()
            };
            let Some(member) = member else { continue };
            let vfs = self.backend_of(&member)?;
            let native = member.native(&rel);
            if let Some(parent) = Some(omni_vfs::parent(&native)) {
                if !parent.is_empty() {
                    let _ = vfs.create_dir(parent);
                }
            }
            let mut cursor = std::io::Cursor::new(data.to_vec());
            match vfs.write(&native, &mut cursor, data.len() as u64, cancel) {
                Ok(_) => written.push((id.clone(), member)),
                Err(e) => {
                    // Roll back so the manifest never claims a copy that is not
                    // there.
                    for (_, done_member) in &written {
                        if let Ok(v) = self.backend_of(done_member) {
                            let _ = v.delete(&done_member.native(&rel));
                        }
                    }
                    return Err(Error::Other(format!(
                        "could not write '{rel}' to member {id}: {e}"
                    )));
                }
            }
        }

        let modified = omni_core::paths::now_unix();
        let mut manifest = self.manifest.write();
        for (id, _) in &written {
            manifest.add(&rel, id, data.len() as u64, modified);
        }
        let _ = self.store.save(&manifest);
        Ok(Placement {
            path: rel,
            members: written.into_iter().map(|(id, _)| id).collect(),
            size: data.len() as u64,
        })
    }

    /// Read a file only from the members the manifest records.
    ///
    /// Unlike `get`, this never probes: it answers "is a recorded copy still
    /// there?", which is what a recovery pass needs. `get` deliberately probes,
    /// because a user opening a file wants it found even after a manifest loss.
    pub fn get_recorded(&self, rel: &str) -> Result<Vec<u8>> {
        let rel = omni_core::hash::normalize_path(rel)?;
        let mapping = {
            let m = self.manifest.read();
            m.get(&rel).cloned()
        };
        let Some(map) = mapping else {
            return Err(Error::NotFound(rel));
        };
        let cluster = self.cluster.read();
        for id in &map.members {
            let Some(member) = cluster.member(id) else { continue };
            let Ok(vfs) = self.backend_of(member) else { continue };
            if let Some(out) = read_all_of(vfs.as_ref(), &member.native(&rel)) {
                return Ok(out);
            }
        }
        Err(Error::NotFound(format!(
            "'{rel}': no recorded copy is readable"
        )))
    }

    /// Read a file from whichever member holds it.
    pub fn get(&self, rel: &str) -> Result<Vec<u8>> {
        let rel = omni_core::hash::normalize_path(rel)?;
        let mapping = {
            let m = self.manifest.read();
            m.get(&rel).cloned()
        };
        if let Some(map) = &mapping {
            let cluster = self.cluster.read();
            for id in &map.members {
                let Some(member) = cluster.member(id) else { continue };
                let Ok(vfs) = self.backend_of(member) else {
                    continue;
                };
                let native = member.native(&rel);
                let out = read_all_of(vfs.as_ref(), &native);
                if let Some(out) = out {
                    return Ok(out);
                }
            }
        }
        // No manifest, or every recorded copy is gone: probe the members. This is
        // what makes a cluster recoverable from bare accounts.
        let cluster = self.cluster.read();
        for member in &cluster.members {
            let Ok(vfs) = self.backend_of(member) else {
                continue;
            };
            let native = member.native(&rel);
            if let Some(out) = read_all_of(vfs.as_ref(), &native) {
                if !out.is_empty() {
                    return Ok(out);
                }
            }
        }
        Err(Error::NotFound(format!(
            "'{rel}' is on no reachable member"
        )))
    }

    /// Delete every copy and forget the file.
    pub fn delete(&self, rel: &str) -> Result<usize> {
        let rel = omni_core::hash::normalize_path(rel)?;
        let cluster = self.cluster.read();
        let mut removed = 0;
        for member in &cluster.members {
            if member.read_only {
                continue;
            }
            let Ok(vfs) = self.backend_of(member) else {
                continue;
            };
            if vfs.delete(&member.native(&rel)).is_ok() {
                removed += 1;
            }
        }
        if removed == 0 {
            return Err(Error::NotFound(rel));
        }
        let mut manifest = self.manifest.write();
        manifest.remove_path(&rel);
        let _ = self.store.save(&manifest);
        Ok(removed)
    }

    /// List one directory level across every member, deduplicated.
    pub fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let dir = omni_core::hash::normalize_path(dir)?;
        let cluster = self.cluster.read();
        let mut seen: BTreeMap<String, Entry> = BTreeMap::new();
        for member in &cluster.members {
            let Ok(vfs) = self.backend_of(member) else {
                continue;
            };
            let native = member.native(&dir);
            let Ok(entries) = vfs.list(&native) else {
                continue;
            };
            for mut e in entries {
                // Strip the member's prefix so paths are cluster-relative.
                if !member.prefix.is_empty() {
                    let p = member.prefix.trim_end_matches('/');
                    if let Some(rest) = e.path.strip_prefix(p) {
                        e.path = rest.trim_start_matches('/').to_string();
                    }
                }
                if e.path == dir && e.is_dir {
                    continue;
                }
                seen.entry(e.name.clone()).or_insert(e);
            }
        }
        Ok(seen.into_values().collect())
    }

    /// Total and free bytes across every member.
    pub fn capacity(&self) -> (u64, u64) {
        let cluster = self.cluster.read();
        let mut total = 0u64;
        let mut free = 0u64;
        for member in &cluster.members {
            let Ok(vfs) = self.backend_of(member) else {
                continue;
            };
            if let Ok(Some(s)) = vfs.space() {
                total += s.total;
                free += s.free;
            }
        }
        (total, free)
    }

    /// Files that are short of their target copy count **in reality**.
    ///
    /// The manifest says what we *think* is stored; a member can lose a body
    /// without telling anyone. Counting manifest entries alone would report a
    /// cluster as healthy while a file has one copy left, so every recorded copy
    /// is checked.
    pub fn degraded(&self) -> Vec<FileMapping> {
        let want = self.cluster.read().redundancy;
        let manifest = self.manifest.read().clone();
        let mut out = Vec::new();
        for f in manifest.files.values() {
            let live = f
                .members
                .iter()
                .filter(|id| {
                    let member = {
                        let c = self.cluster.read();
                        c.member(id).cloned()
                    };
                    match member {
                        Some(m) => self.member_has(&m, &f.path),
                        None => false,
                    }
                })
                .count() as u8;
            if live < want {
                let mut measured = f.clone();
                measured.members.truncate(live as usize);
                out.push(measured);
            }
        }
        out
    }
}

/// Read a whole file through a trait object, ending the borrow before we return.
fn read_all_of(vfs: &dyn Vfs, path: &str) -> Option<Vec<u8>> {
    let mut r = vfs.read(path, 0, None).ok()?;
    let mut out = Vec::new();
    r.read_to_end(&mut out).ok()?;
    Some(out)
}

impl omni_vfs::Vfs for ClusterVolume {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> omni_vfs::BackendKind {
        omni_vfs::BackendKind::Cluster
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        ClusterVolume::list(self, path)
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        let rel = omni_core::hash::normalize_path(path)?;
        if let Some(m) = self.manifest.read().get(&rel) {
            return Ok(Entry::file(&rel, m.size));
        }
        for e in self.list(omni_vfs::parent(&rel))? {
            if e.path == rel || e.name == omni_vfs::leaf(&rel) {
                return Ok(e);
            }
        }
        Err(Error::NotFound(rel))
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        let cluster = self.cluster.read();
        let mut made = false;
        for member in cluster.members.iter().filter(|m| !m.read_only) {
            let Ok(vfs) = self.backend_of(member) else {
                continue;
            };
            if vfs.create_dir(&member.native(path)).is_ok() {
                made = true;
            }
        }
        if made {
            Ok(())
        } else {
            Err(Error::NotFound(path.to_string()))
        }
    }

    fn read(
        &self,
        path: &str,
        offset: u64,
        len: Option<u64>,
    ) -> Result<Box<dyn std::io::Read + Send + '_>> {
        let data = self.get(path)?;
        let start = (offset as usize).min(data.len());
        let end = match len {
            Some(l) => (start + l as usize).min(data.len()),
            None => data.len(),
        };
        Ok(Box::new(std::io::Cursor::new(data[start..end].to_vec())))
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn std::io::Read,
        size_hint: u64,
        cancel: &Cancel,
    ) -> Result<Entry> {
        let mut data = Vec::with_capacity(size_hint as usize);
        src.read_to_end(&mut data)?;
        let placed = self.put(path, &data, cancel)?;
        Ok(Entry::file(&placed.path, placed.size))
    }

    fn delete(&self, path: &str) -> Result<()> {
        ClusterVolume::delete(self, path).map(|_| ())
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        let data = self.get(from)?;
        self.put(to, &data, &Cancel::new())?;
        ClusterVolume::delete(self, from).map(|_| ())
    }

    fn space(&self) -> Result<Option<omni_vfs::Space>> {
        let (total, free) = self.capacity();
        if total == 0 {
            return Ok(None);
        }
        Ok(Some(omni_vfs::Space::new(total, free)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omni_vfs::MemoryProvider;
    use std::io::Cursor;

    fn volume(n: usize, redundancy: u8) -> (ClusterVolume, Vec<Arc<MemoryProvider>>) {
        let mut c = Cluster::new("test");
        c.redundancy = redundancy;
        let mut backends: BTreeMap<String, Arc<dyn Vfs>> = BTreeMap::new();
        let mut provs = Vec::new();
        for i in 0..n {
            let p = Arc::new(MemoryProvider::new(format!("b{i}")));
            let m = ClusterMember::new(format!("m{i}"), format!("b{i}"), format!("Account {i}"));
            c.members.push(m);
            backends.insert(format!("b{i}"), p.clone() as Arc<dyn Vfs>);
            provs.push(p);
        }
        (ClusterVolume::new(c, backends), provs)
    }

    #[test]
    fn a_file_lands_on_a_member_and_reads_back() {
        let (v, provs) = volume(3, 1);
        let placed = v.put("docs/a.txt", b"hello", &Cancel::new()).unwrap();
        assert_eq!(placed.members.len(), 1);
        assert_eq!(v.get("docs/a.txt").unwrap(), b"hello");
        // It really is on a backend, not in memory here.
        let found = provs
            .iter()
            .any(|p| p.stat("docs/a.txt").is_ok());
        assert!(found);
    }

    #[test]
    fn redundancy_puts_copies_on_distinct_members() {
        let (v, provs) = volume(3, 2);
        let placed = v.put("a.bin", b"payload", &Cancel::new()).unwrap();
        assert_eq!(placed.members.len(), 2);
        assert_ne!(placed.members[0], placed.members[1]);
        let copies = provs.iter().filter(|p| p.stat("a.bin").is_ok()).count();
        assert_eq!(copies, 2);
    }

    #[test]
    fn reading_survives_one_member_losing_its_copy() {
        let (v, provs) = volume(2, 2);
        v.put("a.txt", b"data", &Cancel::new()).unwrap();
        // Remove the copy from the first backend that has it.
        for p in &provs {
            if p.stat("a.txt").is_ok() {
                p.delete("a.txt").unwrap();
                break;
            }
        }
        assert_eq!(v.get("a.txt").unwrap(), b"data");
    }

    #[test]
    fn a_missing_manifest_is_recovered_by_probing_members() {
        let (v, provs) = volume(2, 1);
        v.put("a.txt", b"orphan", &Cancel::new()).unwrap();
        // Simulate a lost manifest by putting a file directly on a backend.
        let mut c = Cursor::new(b"planted".to_vec());
        provs[1].write("planted.txt", &mut c, 7, &Cancel::new()).unwrap();
        assert_eq!(v.get("planted.txt").unwrap(), b"planted");
    }

    #[test]
    fn listing_merges_members_without_duplicates() {
        let (v, provs) = volume(2, 1);
        v.put("shared.txt", b"x", &Cancel::new()).unwrap();
        provs[0]
            .write("only-a.txt", &mut Cursor::new(b"a".to_vec()), 1, &Cancel::new())
            .unwrap();
        let names: Vec<String> = v.list("").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names.iter().filter(|n| *n == "shared.txt").count(), 1);
        assert!(names.contains(&"only-a.txt".to_string()));
    }

    #[test]
    fn read_only_members_never_receive_data() {
        let (v, _) = volume(2, 1);
        {
            let mut c = v.cluster.write();
            c.members[0].read_only = true;
        }
        let placed = v.put("a.txt", b"x", &Cancel::new()).unwrap();
        assert_eq!(placed.members, vec!["m1".to_string()]);
    }

    #[test]
    fn priority_tiers_are_filled_first() {
        let (v, _) = volume(2, 1);
        {
            let mut c = v.cluster.write();
            c.members[0].priority = 0;
            c.members[1].priority = 5;
        }
        let placed = v.put("a.txt", b"x", &Cancel::new()).unwrap();
        assert_eq!(placed.members, vec!["m0".to_string()]);
    }

    #[test]
    fn deletion_removes_every_copy() {
        let (v, provs) = volume(2, 2);
        v.put("a.txt", b"x", &Cancel::new()).unwrap();
        let n = v.delete("a.txt").unwrap();
        assert_eq!(n, 2);
        assert!(v.get("a.txt").is_err());
        assert!(provs.iter().all(|p| p.stat("a.txt").is_err()));
    }

    #[test]
    fn capacity_sums_the_members() {
        let (v, _) = volume(3, 1);
        let (total, free) = v.capacity();
        assert_eq!(total, 3 * (1u64 << 40));
        assert!(free > 0 && free <= total);
    }

    #[test]
    fn degraded_files_are_reported() {
        let (v, _) = volume(2, 2);
        v.put("a.txt", b"x", &Cancel::new()).unwrap();
        assert!(v.degraded().is_empty());
        {
            let mut c = v.cluster.write();
            c.redundancy = 3;
        }
        assert_eq!(v.degraded().len(), 1);
    }

    #[test]
    fn prefixes_keep_members_separate() {
        let (mut v, _) = volume(1, 1);
        {
            let mut c = v.cluster.write();
            c.members[0].prefix = "omnidrive".into();
        }
        v.put("a.txt", b"x", &Cancel::new()).unwrap();
        // The mapping uses the logical path, and the backend holds the prefixed one.
        assert_eq!(v.get("a.txt").unwrap(), b"x");
        assert_eq!(
            v.cluster.read().members[0].native("a.txt"),
            "omnidrive/a.txt"
        );
    }

    #[test]
    fn a_write_with_no_room_is_a_quota_error() {
        let (v, _) = volume(1, 1);
        {
            let mut c = v.cluster.write();
            c.members[0].read_only = true;
        }
        let err = v.put("a.txt", b"x", &Cancel::new()).unwrap_err();
        assert!(matches!(err, Error::Quota(_)), "{err}");
    }
}
