//! Bringing a cluster back to full redundancy after a member disappears.

use crate::cluster::{Cluster, ClusterVolume};
use crate::manifest::FileMapping;
use omni_core::job::Cancel;
use omni_core::Result;

/// What a recovery pass did.
#[derive(Debug, Clone, Default)]
pub struct RecoveryReport {
    pub checked: u64,
    pub restored: u64,
    pub failed: u64,
    pub bytes: u64,
    /// Files that could not be rebuilt because no copy survived.
    pub lost: Vec<String>,
    pub problems: Vec<String>,
}

impl RecoveryReport {
    pub fn ok(&self) -> bool {
        self.lost.is_empty() && self.failed == 0
    }
    pub fn summary(&self) -> String {
        if self.checked == 0 {
            return "nothing to check".into();
        }
        let mut s = format!("{} checked, {} restored", self.checked, self.restored);
        if self.bytes > 0 {
            s.push_str(&format!(", {} copied", omni_core::fmt::bytes(self.bytes)));
        }
        if !self.lost.is_empty() {
            s.push_str(&format!(", {} unrecoverable", self.lost.len()));
        }
        s
    }
}

/// Replicate every file that is below the cluster's copy target.
///
/// A file is only reported lost when *no* member still holds it — a missing copy
/// on one member is an inconvenience, a missing file everywhere is data loss.
pub fn recover(volume: &ClusterVolume, cancel: &Cancel) -> Result<RecoveryReport> {
    let cluster = volume.cluster();
    let want = cluster.redundancy.clamp(1, 3) as usize;
    let mut report = RecoveryReport::default();

    for mapping in volume.manifest().files.values().cloned() {
        cancel.check()?;
        report.checked += 1;
        // Count what is actually readable, not what the manifest remembers: a
        // member can lose a body silently and the record would look complete.
        let cluster = volume.cluster();
        let recorded_live = mapping
            .members
            .iter()
            .filter(|id| match cluster.member(id) {
                Some(m) => volume.member_has(m, &mapping.path),
                None => false,
            })
            .count();
        if recorded_live >= want {
            continue;
        }
        // Read from a surviving copy.
        let data = match volume.get_recorded(&mapping.path) {
            Ok(d) => d,
            Err(_) => {
                report.lost.push(mapping.path.clone());
                report.problems.push(format!(
                    "{}: no surviving copy to rebuild from",
                    mapping.path
                ));
                continue;
            }
        };
        match volume.put(&mapping.path, &data, cancel) {
            Ok(placed) => {
                if placed.members.len() >= want {
                    report.restored += 1;
                    report.bytes += placed.size;
                } else {
                    report.failed += 1;
                    report.problems.push(format!(
                        "{}: only {} of {want} copies could be placed",
                        mapping.path,
                        placed.members.len()
                    ));
                }
            }
            Err(e) => {
                report.failed += 1;
                report
                    .problems
                    .push(format!("{}: {e}", mapping.path));
            }
        }
    }
    Ok(report)
}

/// Members whose recorded copies are no longer readable.
pub fn missing_members(volume: &ClusterVolume) -> Vec<String> {
    let cluster = volume.cluster();
    let mut gone = Vec::new();
    for m in &cluster.members {
        // A member is considered gone when a probe write cannot even list.
        if volume.get("").is_err() && volume.list("").is_err() {
            gone.push(m.id.clone());
        }
    }
    gone
}

/// The cluster's logical files that currently have too few copies.
pub fn under_replicated(volume: &ClusterVolume) -> Vec<FileMapping> {
    volume.degraded()
}

/// A short health sentence for the UI.
pub fn health(cluster: &Cluster, volume: &ClusterVolume) -> String {
    let (total, free) = volume.capacity();
    let degraded = volume.degraded().len();
    let members = cluster.members.len();
    if members == 0 {
        return "no members yet".into();
    }
    if degraded > 0 {
        return format!(
            "{degraded} file(s) have fewer than {} copies",
            cluster.redundancy
        );
    }
    format!(
        "{members} member(s), {} free of {}",
        omni_core::fmt::bytes(free),
        omni_core::fmt::bytes(total)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::ClusterMember;
    use omni_vfs::{MemoryProvider, Vfs};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn volume(n: usize, redundancy: u8) -> (ClusterVolume, Vec<Arc<MemoryProvider>>) {
        let mut c = Cluster::new("t");
        c.redundancy = redundancy;
        let mut backends: BTreeMap<String, Arc<dyn Vfs>> = BTreeMap::new();
        let mut provs = Vec::new();
        for i in 0..n {
            let p = Arc::new(MemoryProvider::new(format!("b{i}")));
            c.members
                .push(ClusterMember::new(format!("m{i}"), format!("b{i}"), format!("A{i}")));
            backends.insert(format!("b{i}"), p.clone() as Arc<dyn Vfs>);
            provs.push(p);
        }
        (ClusterVolume::new(c, backends), provs)
    }

    #[test]
    fn a_complete_cluster_needs_no_work() {
        let (v, _) = volume(2, 2);
        v.put("a.txt", b"x", &Cancel::new()).unwrap();
        let r = recover(&v, &Cancel::new()).unwrap();
        assert_eq!(r.checked, 1);
        assert!(r.ok());
        assert_eq!(r.restored, 0);
    }

    #[test]
    fn a_lost_copy_is_restored() {
        let (v, provs) = volume(2, 2);
        v.put("a.txt", b"data", &Cancel::new()).unwrap();
        // A member loses its copy without the manifest knowing.
        provs[0].delete("a.txt").unwrap();
        // The manifest still claims two copies, so recovery has work to do.
        let before = v.manifest().get("a.txt").unwrap().members.len();
        assert_eq!(before, 2);
        let r = recover(&v, &Cancel::new()).unwrap();
        assert!(r.ok(), "{:?} {:?}", r.problems, r.lost);
        let copies = provs.iter().filter(|p| p.stat("a.txt").is_ok()).count();
        assert_eq!(copies, 2, "the copy should have been rebuilt");
    }

    #[test]
    fn a_file_lost_everywhere_is_reported_not_hidden() {
        let (v, provs) = volume(2, 2);
        v.put("a.txt", b"data", &Cancel::new()).unwrap();
        for p in &provs {
            let _ = p.delete("a.txt");
        }
        // The manifest still claims both copies exist, but neither reads.
        assert_eq!(v.manifest().get("a.txt").unwrap().members.len(), 2);
        assert!(v.get_recorded("a.txt").is_err());
        let r = recover(&v, &Cancel::new()).unwrap();
        assert_eq!(r.lost, vec!["a.txt".to_string()]);
        assert!(!r.ok());
    }

    #[test]
    fn raising_redundancy_triggers_replication() {
        let (mut v, _) = volume(3, 1);
        v.put("a.txt", b"x", &Cancel::new()).unwrap();
        v.with_cluster(|c| c.redundancy = 2);
        let r = recover(&v, &Cancel::new()).unwrap();
        assert_eq!(r.restored, 1);
        assert!(r.ok());
    }

    #[test]
    fn health_wording() {
        let (v, _) = volume(2, 1);
        let c = v.cluster();
        assert!(health(&c, &v).contains("2 member"));
        let empty = Cluster::new("empty");
        let vol = ClusterVolume::new(empty.clone(), BTreeMap::new());
        assert_eq!(health(&empty, &vol), "no members yet");
    }

    #[test]
    fn cancellation_stops_recovery() {
        let (v, _) = volume(2, 2);
        v.put("a.txt", b"x", &Cancel::new()).unwrap();
        let c = Cancel::new();
        c.cancel("stop");
        assert!(recover(&v, &c).is_err());
    }

    #[test]
    fn summary_wording() {
        let r = RecoveryReport::default();
        assert_eq!(r.summary(), "nothing to check");
        let r = RecoveryReport {
            checked: 5,
            restored: 2,
            bytes: 2048,
            ..Default::default()
        };
        assert!(r.summary().contains("2 restored"));
    }
}
