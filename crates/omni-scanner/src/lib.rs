//! `omni-scanner` — the StableBit Scanner equivalent.
//!
//! Disk health from SMART, a real read-verification surface scan, temperature
//! tracking and a verdict that says what to do. When SMART is unavailable the
//! verdict is `Unknown`, never `healthy` — pretending a disk is fine is the one
//! thing a health tool must not do.

pub mod health;
pub mod smart;
pub mod surface;
pub mod temperature;

pub use health::{DiskHealth, Verdict};
pub use smart::{parse_smart_json, SmartInfo};
pub use surface::{SurfaceReport, SurfaceScan};
pub use temperature::{TempHistory, TempState};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_compiles() {
        assert!(true);
    }
}
