//! `omni-analyzer` — the Air Cloud Analyzer equivalent.
//!
//! Reads metadata only: a scan never downloads a file body. That is the whole
//! point — you can see that 40 GB is video before you decide what to delete.

pub mod category;
pub mod cleanup;
pub mod duplicate;
pub mod scan;
pub mod sunburst;

pub use category::Category;
pub use cleanup::{CleanupPlan, CleanupResult};
pub use duplicate::{DuplicateGroup, Duplicates};
pub use scan::{Analysis, Scanner};
pub use sunburst::TreeNode;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_compiles() {
        assert!(true);
    }
}
