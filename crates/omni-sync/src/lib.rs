//! `omni-sync` — the Air Explorer sync engine plus a real scheduler.
//!
//! One job = one direction of intent (mirror, copy, two-way, incremental,
//! backup) between two folders on any backends. The engine delegates the byte
//! moving to [`omni_vfs::transfer`] so behaviour cannot drift between the
//! Explorer and a scheduled job.

pub mod engine;
pub mod job;
pub mod schedule;
pub mod watcher;

pub use engine::{run, DryRun, PlannedAction};
pub use job::{JobStore, SyncJob};
pub use schedule::{Schedule, Scheduler};

#[cfg(test)]
mod tests {
    #[test]
    fn crate_compiles() {
        assert!(true);
    }
}
