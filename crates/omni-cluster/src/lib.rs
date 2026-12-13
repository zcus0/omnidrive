//! `omni-cluster` — the Air Cluster equivalent.
//!
//! Several storage accounts become one volume. Three free 15 GB accounts behave
//! like a 45 GB drive, with each file placed on the account with the most room
//! and, if you ask for it, a second copy on a *different* account.

pub mod cluster;
pub mod encrypt;
pub mod manifest;
pub mod recover;

pub use cluster::{Cluster, ClusterMember, ClusterVolume, Placement};
pub use manifest::{FileMapping, Manifest};
pub use recover::RecoveryReport;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_compiles() {
        assert!(true);
    }
}
