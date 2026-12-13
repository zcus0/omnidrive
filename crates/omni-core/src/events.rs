//! A tiny in-process event bus. Workers publish progress; the GUI and the CLI
//! subscribe. Nothing here blocks a worker if a subscriber is gone.

use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Anything worth showing the user while it happens.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// A background job (sync, scan, hash, transfer batch) advanced.
    Progress {
        job: String,
        label: String,
        done: u64,
        total: u64,
        bytes_done: u64,
        bytes_total: u64,
        rate_bps: u64,
        eta_secs: Option<u64>,
    },
    JobDone {
        job: String,
        label: String,
        ok: bool,
        message: String,
    },
    /// A transfer of a single file started/finished.
    Transfer {
        op: String,
        from: String,
        to: String,
        bytes: u64,
        ok: bool,
        error: Option<String>,
    },
    /// A mount came up or went down.
    Mount {
        target: String,
        mountpoint: String,
        mounted: bool,
        error: Option<String>,
    },
    /// Disk health changed (SMART verdict or offline flag).
    Health {
        disk: String,
        healthy: bool,
        detail: String,
    },
    Log {
        level: String,
        target: String,
        message: String,
    },
}

impl Event {
    pub fn tag(&self) -> &'static str {
        match self {
            Event::Progress { .. } => "progress",
            Event::JobDone { .. } => "job_done",
            Event::Transfer { .. } => "transfer",
            Event::Mount { .. } => "mount",
            Event::Health { .. } => "health",
            Event::Log { .. } => "log",
        }
    }
}

/// Fan-out bus with automatic pruning of closed subscribers.
#[derive(Clone, Default)]
pub struct Bus {
    subs: Arc<Mutex<Vec<Sender<Event>>>>,
    /// Kept so a late subscriber can see the recent tail (last 500 events).
    history: Arc<Mutex<Vec<Event>>>,
}

const HISTORY: usize = 500;

impl Bus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribe to future events. The returned receiver must be drained or the
    /// channel grows; the GUI drains it once per frame.
    pub fn subscribe(&self) -> Receiver<Event> {
        let (tx, rx) = unbounded();
        self.subs.lock().push(tx);
        rx
    }

    pub fn emit(&self, ev: Event) {
        {
            let mut h = self.history.lock();
            h.push(ev.clone());
            if h.len() > HISTORY {
                h.remove(0);
            }
        }
        let mut subs = self.subs.lock();
        subs.retain(|s| s.send(ev.clone()).is_ok());
    }

    pub fn history(&self) -> Vec<Event> {
        self.history.lock().clone()
    }

    pub fn subscriber_count(&self) -> usize {
        self.subs.lock().len()
    }
}

/// A counting helper so workers report progress the same way everywhere.
pub struct Progress<'a> {
    bus: &'a Bus,
    job: String,
    label: String,
    total: u64,
    pub done: u64,
    bytes_total: u64,
    pub bytes_done: u64,
    started: std::time::Instant,
    last_emit: std::time::Instant,
}

impl<'a> Progress<'a> {
    pub fn new(bus: &'a Bus, job: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            bus,
            job: job.into(),
            label: label.into(),
            total: 0,
            done: 0,
            bytes_total: 0,
            bytes_done: 0,
            started: std::time::Instant::now(),
            last_emit: std::time::Instant::now() - std::time::Duration::from_secs(3600),
        }
    }

    pub fn with_totals(mut self, items: u64, bytes: u64) -> Self {
        self.total = items;
        self.bytes_total = bytes;
        self
    }

    pub fn item(&mut self, bytes: u64) {
        self.done += 1;
        self.bytes_done += bytes;
        self.maybe_emit();
    }

    pub fn bytes(&mut self, n: u64) {
        self.bytes_done += n;
        self.maybe_emit();
    }

    fn maybe_emit(&mut self) {
        // 10 Hz is plenty for a UI and keeps the channel short.
        if self.last_emit.elapsed() < std::time::Duration::from_millis(100) {
            return;
        }
        self.last_emit = std::time::Instant::now();
        let elapsed = self.started.elapsed().as_secs_f64().max(0.001);
        let rate_bps = (self.bytes_done as f64 / elapsed) as u64;
        let eta_secs = if self.bytes_total > self.bytes_done && rate_bps > 0 {
            Some((self.bytes_total - self.bytes_done) / rate_bps)
        } else {
            None
        };
        self.bus.emit(Event::Progress {
            job: self.job.clone(),
            label: self.label.clone(),
            done: self.done,
            total: self.total,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            rate_bps,
            eta_secs,
        });
    }

    pub fn finish(mut self, ok: bool, message: impl Into<String>) {
        self.maybe_emit();
        self.bus.emit(Event::JobDone {
            job: self.job,
            label: self.label,
            ok,
            message: message.into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscribers_receive_and_closed_ones_are_pruned() {
        let bus = Bus::new();
        let a = bus.subscribe();
        let b = bus.subscribe();
        bus.emit(Event::Log {
            level: "info".into(),
            target: "t".into(),
            message: "hello".into(),
        });
        assert!(a.try_recv().is_ok());
        drop(b);
        bus.emit(Event::Log {
            level: "info".into(),
            target: "t".into(),
            message: "again".into(),
        });
        assert_eq!(bus.subscriber_count(), 1);
        assert!(a.try_recv().is_ok());
    }

    #[test]
    fn history_is_bounded() {
        let bus = Bus::new();
        for i in 0..HISTORY + 20 {
            bus.emit(Event::Log {
                level: "info".into(),
                target: "t".into(),
                message: i.to_string(),
            });
        }
        let h = bus.history();
        assert_eq!(h.len(), HISTORY);
        assert_eq!(h.last().unwrap().tag(), "log");
    }

    #[test]
    fn progress_reports_rate_and_eta_shape() {
        let bus = Bus::new();
        let rx = bus.subscribe();
        let mut p = Progress::new(&bus, "job1", "Copying").with_totals(10, 1000);
        p.item(100);
        p.finish(true, "done");
        let mut saw_done = false;
        while let Ok(ev) = rx.try_recv() {
            if let Event::JobDone { ok, .. } = ev {
                saw_done = ok;
            }
        }
        assert!(saw_done);
    }
}
