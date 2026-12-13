//! One-way cancellation + rate limiting shared by long jobs (scan, sync,
//! transfer, hash). Atomic rather than a channel so a job can be cancelled from
//! the GUI while the worker thread is inside a blocking read.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    reason: Arc<parking_lot::Mutex<Option<String>>>,
}

impl Cancel {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A plain (non-Arc) handle sharing the same flag.
    pub fn handle() -> Self {
        Self::default()
    }

    pub fn cancel(&self, why: impl Into<String>) {
        *self.reason.lock() = Some(why.into());
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    pub fn reason(&self) -> Option<String> {
        self.reason.lock().clone()
    }

    /// `Err(Cancelled)` when the job has been stopped.
    pub fn check(&self) -> crate::error::Result<()> {
        if self.cancelled() {
            Err(crate::error::Error::Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn reset(&self) {
        *self.reason.lock() = None;
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// Bytes-per-second limiter that also honours cancellation and counts work done.
#[derive(Debug)]
pub struct Throttle {
    bytes_per_sec: u64,
    started: Instant,
    moved: AtomicU64,
}

impl Throttle {
    /// `bytes_per_sec == 0` means unlimited.
    pub fn new(bytes_per_sec: u64) -> Self {
        Self {
            bytes_per_sec,
            started: Instant::now(),
            moved: AtomicU64::new(0),
        }
    }

    pub fn moved(&self) -> u64 {
        self.moved.load(Ordering::Relaxed)
    }

    pub fn is_limited(&self) -> bool {
        self.bytes_per_sec > 0
    }

    /// Account for `n` bytes just processed and sleep if we are ahead of budget.
    pub fn charge(&self, n: u64, cancel: &Cancel) -> crate::error::Result<()> {
        let total = self.moved.fetch_add(n, Ordering::Relaxed) + n;
        if self.bytes_per_sec == 0 {
            cancel.check()?;
            return Ok(());
        }
        let target = Duration::from_secs_f64(total as f64 / self.bytes_per_sec as f64);
        let elapsed = self.started.elapsed();
        if target > elapsed {
            let nap = target - elapsed;
            // Sleep in slices so a cancel during a long nap is noticed quickly.
            let slice = Duration::from_millis(100);
            let mut left = nap;
            while left > Duration::ZERO {
                cancel.check()?;
                let s = left.min(slice);
                std::thread::sleep(s);
                left -= s;
            }
        }
        cancel.check()
    }
}

/// Effective throughput in bytes/sec (0 when the job just started).
pub fn rate(moved: u64, elapsed: Duration) -> u64 {
    let secs = elapsed.as_secs_f64();
    if secs <= 0.0 {
        0
    } else {
        (moved as f64 / secs) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_is_visible_to_workers() {
        let c = Cancel::new();
        assert!(c.check().is_ok());
        c.cancel("user stopped it");
        assert!(c.cancelled());
        assert!(c.check().is_err());
        assert_eq!(c.reason().as_deref(), Some("user stopped it"));
        c.reset();
        assert!(!c.cancelled());
    }

    #[test]
    fn throttle_limits_and_counts() {
        let t = Throttle::new(10_000);
        let c = Cancel::new();
        let start = Instant::now();
        t.charge(5_000, &c).unwrap();
        t.charge(5_000, &c).unwrap();
        assert_eq!(t.moved(), 10_000);
        // 1 second of budget for the second chunk -> must actually wait
        assert!(start.elapsed() >= Duration::from_millis(80));
    }

    #[test]
    fn unlimited_throttle_does_not_sleep() {
        let t = Throttle::new(0);
        let c = Cancel::new();
        let start = Instant::now();
        for _ in 0..100 {
            t.charge(1_000_000, &c).unwrap();
        }
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(!t.is_limited());
    }

    #[test]
    fn cancel_interrupts_a_long_nap() {
        let t = Arc::new(Throttle::new(10));
        let c = Cancel::new();
        let c2 = c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            c2.cancel("stop");
        });
        let start = Instant::now();
        // 10 bytes/sec budget for 1000 bytes = 100s; must abort far sooner.
        assert!(t.charge(1_000, &c).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
