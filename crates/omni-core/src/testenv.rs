//! Test-only helper: serialise tests that change the process environment.
//!
//! `std::env::set_var` is process-wide, so two tests setting it in parallel
//! would read each other's value. Every such test takes this lock.

use parking_lot::Mutex;
use std::path::PathBuf;

static LOCK: Mutex<()> = Mutex::new(());

/// A lock plus a fresh data directory, removed on drop.
pub struct TempData {
    _guard: parking_lot::MutexGuard<'static, ()>,
    pub dir: PathBuf,
    previous: Option<std::ffi::OsString>,
}

impl TempData {
    pub fn new(tag: &str) -> Self {
        let guard = LOCK.lock();
        let dir = std::env::temp_dir().join(format!(
            "omni-test-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let previous = std::env::var_os(crate::paths::DATA_ENV);
        std::env::set_var(crate::paths::DATA_ENV, &dir);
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
        match self.previous.take() {
            Some(v) => std::env::set_var(crate::paths::DATA_ENV, v),
            None => std::env::remove_var(crate::paths::DATA_ENV),
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
