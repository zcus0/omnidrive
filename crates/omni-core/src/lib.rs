//! `omni-core` — the primitives every other OmniDrive crate builds on.
//!
//! Nothing in here knows about clouds, pools or the UI. It is the vocabulary:
//! errors, paths, atomic files, hashing, globs, settings, events, formatting.

pub mod error;
pub mod events;
pub mod fmt;
pub mod glob;
pub mod hash;
pub mod job;
pub mod logging;
pub mod paths;
pub mod settings;
pub mod store;

/// Test-only helpers. Enabled by the `testenv` feature so other crates' tests
/// can redirect the data directory without racing each other.
#[cfg(any(test, feature = "testenv"))]
pub mod testenv;

pub use error::{Error, Result};
pub use events::{Bus, Event, Progress};
pub use fmt::{bytes, bytes_with, count, duration, middle_truncate, rate, when};
pub use hash::{hex, normalize_path, sha256_bytes, sha256_hex};
pub use job::{Cancel, Throttle};
pub use settings::{ConflictPolicy, Settings, SizeUnit, Theme};

/// The user agent every HTTP call identifies as.
pub const USER_AGENT: &str = concat!("OmniDrive/", env!("CARGO_PKG_VERSION"));

/// Version string shown in the UI.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Root folder names used on member disks so a pool is recognisable by eye and
/// recoverable by hand.
pub mod layout {
    /// Directory created at the root of every pool member.
    pub const POOL_ROOT: &str = ".omnipool";
    /// Manifest copy written into every member.
    pub const MANIFEST: &str = "pool.json";
    /// Chunked file data lives here when a file is split across disks.
    pub const CHUNKS: &str = "chunks";
    /// Hidden directory used by the local vault backend.
    pub const VAULT: &str = ".omnivault";
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_not_empty() {
        assert!(!super::VERSION.is_empty());
    }
}
