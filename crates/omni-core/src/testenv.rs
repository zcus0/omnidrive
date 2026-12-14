//! Test-only helper: serialise tests that change the process environment.
//!
//! `std::env::set_var` is process-wide, so two tests setting it in parallel
//! would read each other's value. Every such test takes this lock.

use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static LOCK: Mutex<()> = Mutex::new(());
static HELD: AtomicBool = AtomicBool::new(false);

/// A lock plus a fresh data directory, removed on drop.
pub struct TempData {
    _guard: parking_lot::MutexGuard<'static, ()>,
    pub dir: PathBuf,
    previous: Option<std::ffi::OsString>,
}

impl TempData {
    pub fn new(tag: &str) -> Self {
        // Serialise first: concurrent tests must queue, not fail.
        let guard = LOCK.lock();
        // Now that we hold the lock, the flag can only be set by a guard taken on
        // this same thread (a nested call), which would have deadlocked instead.
        HELD.store(true, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "omni-test-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let previous = std::env::var_os(crate::paths::DATA_ENV);
        std::env::set_var(crate::paths::DATA_ENV, &dir);
        // The directory is recreated on every call so a leftover from a killed
        // run cannot make a test see stale state.
        Self {
            _guard: guard,
            dir,
            previous,
        }
    }

    pub fn sub(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for TempData {
    fn drop(&mut self) {
        // Restore the previous value first: if the next test's setup runs before
        // this directory is gone, it must not read from it.
        match self.previous.take() {
            Some(v) => std::env::set_var(crate::paths::DATA_ENV, v),
            None => std::env::remove_var(crate::paths::DATA_ENV),
        }
        let _ = std::fs::remove_dir_all(&self.dir);
        HELD.store(false, Ordering::SeqCst);
    }
}
