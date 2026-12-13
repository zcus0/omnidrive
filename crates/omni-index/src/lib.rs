//! `omni-index` — a SQLite metadata index behind every search box.
//!
//! Scanning 500k files across a dozen backends and grepping in memory does not
//! scale; a real index does. This is what makes "find every file over 1 GB from
//! 2019 whose name contains 'backup'" instant.

pub mod db;
pub mod query;
pub mod stats;

pub use db::{Db, IndexEntry};
pub use query::{Query, Sort};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_compiles() {
        assert!(true);
    }
}
