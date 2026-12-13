//! Logging setup + size-capped log files. The GUI attaches a second layer that
//! publishes every line to the event bus so the Logs page shows live output.

use crate::events::{Bus, Event};
use std::path::PathBuf;
use tracing::field::{Field, Visit};
use tracing::{Event as TracingEvent, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Publishes formatted lines to the bus.
struct BusLayer {
    bus: Bus,
}

#[derive(Default)]
struct MsgVisitor {
    message: String,
}

impl Visit for MsgVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if !self.message.is_empty() {
            self.message.push(' ');
        }
        if field.name() == "message" {
            self.message.push_str(&format!("{value:?}"));
        } else {
            self.message.push_str(&format!("{}={:?}", field.name(), value));
        }
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            if !self.message.is_empty() {
                self.message.push(' ');
            }
            self.message.push_str(&format!("{}={}", field.name(), value));
        }
    }
}

impl<S: Subscriber> Layer<S> for BusLayer {
    fn on_event(&self, event: &TracingEvent<'_>, _ctx: Context<'_, S>) {
        let mut v = MsgVisitor::default();
        event.record(&mut v);
        self.bus.emit(Event::Log {
            level: event.metadata().level().to_string().to_lowercase(),
            target: event.metadata().target().to_string(),
            message: v.message,
        });
    }
}

/// Initialise logging once per process. Safe to call twice (second call no-ops).
pub fn init(bus: Bus, level: &str) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("omnidrive={level},omni_{level}=info,{level}")));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(BusLayer { bus })
        .try_init();
}

/// Append one line to `<data>/logs/omnidrive.log`, rotating at ~8 MiB.
pub fn file_log(line: &str) {
    let dir = crate::paths::logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path: PathBuf = dir.join("omnidrive.log");
    rotate_if_big(&path, 8 * 1024 * 1024);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "{line}");
    }
}

fn rotate_if_big(path: &std::path::Path, max: u64) {
    if let Ok(m) = std::fs::metadata(path) {
        if m.len() > max {
            let prev = path.with_extension("log.1");
            let _ = std::fs::remove_file(&prev);
            let _ = std::fs::rename(path, prev);
        }
    }
}

/// Last `n` lines of the log file (for the Logs page on a cold start).
pub fn tail(n: usize) -> Vec<String> {
    let path = crate::paths::logs_dir().join("omnidrive.log");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].iter().map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_log_appends_and_tails() {
        let env = crate::testenv::TempData::new("log");
        crate::paths::ensure_dirs().unwrap();
        file_log("first");
        file_log("second");
        let t = tail(2);
        assert_eq!(t, vec!["first".to_string(), "second".to_string()]);
        drop(env);
    }
}
