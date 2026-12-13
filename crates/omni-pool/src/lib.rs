//! `omni-pool` — the DrivePool equivalent.
//!
//! Several disks (or folders) become one volume. Files are placed by rule, kept
//! at a chosen copy count, verified, and healed when a disk fails or is pulled.
//!
//! The invariant that matters is that a user never loses or corrupts data. Every
//! operation on a pool therefore follows the same order: **write a new copy,
//! verify it, and only then remove the old one.**

pub mod balance;
pub mod duplicate;
pub mod evacuate;
pub mod heal;
pub mod index;
pub mod pool;
pub mod rules;
pub mod volume;

pub use index::{FileIndex, IndexEntry};
pub use pool::{DiskRole, Pool, PoolDisk, PoolStats};
pub use rules::{FolderRule, PlacementRule, RuleSet, SizeRange};
pub use volume::PoolVolume;

use omni_core::Result;

/// Operations a pool can be asked to perform. Bundled so the UI and CLI share
/// one vocabulary and one set of human-readable results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Verify,
    Repair,
    Duplicate,
    Balance,
    Evacuate,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Operation::Verify => "Verify",
            Operation::Repair => "Repair",
            Operation::Duplicate => "Replicate",
            Operation::Balance => "Balance",
            Operation::Evacuate => "Evacuate",
        }
    }
}

/// What an operation did, with counts so a failure is visible.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub files_checked: u64,
    pub files_fixed: u64,
    pub files_failed: u64,
    pub copies_made: u64,
    pub copies_removed: u64,
    pub bytes_moved: u64,
    pub problems: Vec<String>,
    /// Files that could not be made safe (fewer copies than the target).
    pub still_degraded: Vec<String>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.files_failed == 0 && self.still_degraded.is_empty()
    }

    pub fn summary(&self) -> String {
        if self.files_checked == 0 && self.bytes_moved == 0 {
            return "nothing to do".into();
        }
        let mut s = format!("{} checked", self.files_checked);
        if self.files_fixed > 0 {
            s.push_str(&format!(", {} fixed", self.files_fixed));
        }
        if self.copies_made > 0 {
            s.push_str(&format!(", {} copies made", self.copies_made));
        }
        if self.bytes_moved > 0 {
            s.push_str(&format!(", {} moved", omni_core::fmt::bytes(self.bytes_moved)));
        }
        if self.files_failed > 0 {
            s.push_str(&format!(", {} failed", self.files_failed));
        }
        if !self.still_degraded.is_empty() {
            s.push_str(&format!(", {} still degraded", self.still_degraded.len()));
        }
        s
    }
}

/// Where a pool stores its data on each member.
pub fn pool_root(disk_path: &std::path::Path, pool_id: &str) -> std::path::PathBuf {
    disk_path
        .join(omni_core::layout::POOL_ROOT)
        .join(pool_id)
}

/// Ensure the pool folder exists and carries a manifest copy for manual recovery.
pub fn prepare_member(disk_path: &std::path::Path, pool: &Pool) -> Result<()> {
    let root = pool_root(disk_path, &pool.id);
    std::fs::create_dir_all(&root)?;
    let manifest = root.join(omni_core::layout::MANIFEST);
    if !manifest.exists() {
        omni_core::store::write_json(&manifest, pool)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_summary_reads_like_a_sentence() {
        let o = Outcome {
            files_checked: 10,
            copies_made: 2,
            bytes_moved: 2048,
            ..Default::default()
        };
        let s = o.summary();
        assert!(s.contains("10 checked"));
        assert!(s.contains("2 copies made"));
        assert!(o.ok());
    }

    #[test]
    fn degraded_files_make_an_outcome_not_ok() {
        let o = Outcome {
            files_checked: 1,
            still_degraded: vec!["a.txt".into()],
            ..Default::default()
        };
        assert!(!o.ok());
        assert!(o.summary().contains("still degraded"));
    }

    #[test]
    fn pool_root_is_per_member_and_per_pool() {
        let r = pool_root(std::path::Path::new("/mnt/disk1"), "p1");
        assert!(r.ends_with(".omnipool/p1"));
    }
}
