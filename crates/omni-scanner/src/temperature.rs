//! Temperature tracking and the thresholds that keep a drive alive.
//!
//! A background poller samples temperatures, keeps a rolling history, and can
//! pause a surface scan when the disk gets hot — the scan is the thing heating it.

use omni_core::events::{Bus, Event};
use serde::{Deserialize, Serialize};

/// Where a temperature sits relative to the drive's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TempState {
    Cool,
    Warm,
    Hot,
    Critical,
}

impl TempState {
    /// Classify. HDDs run hotter than NVMe normally, so the limits differ.
    pub fn classify(celsius: i64, nvme: bool) -> Self {
        let (warn, hot, crit) = if nvme { (55, 70, 80) } else { (45, 55, 65) };
        if celsius >= crit {
            TempState::Critical
        } else if celsius >= hot {
            TempState::Hot
        } else if celsius >= warn {
            TempState::Warm
        } else {
            TempState::Cool
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TempState::Cool => "cool",
            TempState::Warm => "warm",
            TempState::Hot => "hot",
            TempState::Critical => "critical",
        }
    }

    /// Should a running surface scan be paused?
    pub fn pause_scan(self) -> bool {
        matches!(self, TempState::Hot | TempState::Critical)
    }
}

/// A rolling window of samples.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TempHistory {
    /// (unix seconds, celsius), oldest first.
    samples: Vec<(u64, i64)>,
    max_samples: usize,
}

impl TempHistory {
    pub fn new(max_samples: usize) -> Self {
        Self {
            samples: Vec::new(),
            max_samples: max_samples.max(1),
        }
    }

    pub fn push(&mut self, at: u64, celsius: i64) {
        self.samples.push((at, celsius));
        if self.samples.len() > self.max_samples {
            let drop = self.samples.len() - self.max_samples;
            self.samples.drain(0..drop);
        }
    }

    pub fn latest(&self) -> Option<i64> {
        self.samples.last().map(|(_, c)| *c)
    }

    pub fn peak(&self) -> Option<i64> {
        self.samples.iter().map(|(_, c)| *c).max()
    }

    /// Mean over the window.
    pub fn average(&self) -> Option<f64> {
        if self.samples.is_empty() {
            return None;
        }
        Some(self.samples.iter().map(|(_, c)| *c as f64).sum::<f64>() / self.samples.len() as f64)
    }

    /// The trend in °C per hour, from the first and last sample.
    pub fn trend_per_hour(&self) -> Option<f64> {
        if self.samples.len() < 2 {
            return None;
        }
        let (t0, c0) = self.samples.first()?;
        let (t1, c1) = self.samples.last()?;
        let hours = (*t1 as f64 - *t0 as f64) / 3600.0;
        if hours <= 0.0 {
            return None;
        }
        Some((*c1 as f64 - *c0 as f64) / hours)
    }

    pub fn samples(&self) -> &[(u64, i64)] {
        &self.samples
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Samples one device on an interval and publishes what it sees.
pub struct Poller {
    pub device: String,
    pub nvme: bool,
    pub history: TempHistory,
    last_state: Option<TempState>,
}

impl Poller {
    pub fn new(device: impl Into<String>, nvme: bool, window: usize) -> Self {
        Self {
            device: device.into(),
            nvme,
            history: TempHistory::new(window),
            last_state: None,
        }
    }

    /// Record one reading. Emits an event only when the state changes, so a
    /// sitting-at-41 °C drive does not spam the log.
    pub fn record(&mut self, bus: &Bus, celsius: i64, at: u64) -> TempState {
        self.history.push(at, celsius);
        let state = TempState::classify(celsius, self.nvme);
        if self.last_state != Some(state) {
            bus.emit(Event::Health {
                disk: self.device.clone(),
                healthy: !matches!(state, TempState::Critical),
                detail: format!(
                    "{celsius} °C ({}), peak {} °C",
                    state.label(),
                    self.history.peak().unwrap_or(celsius)
                ),
            });
            self.last_state = Some(state);
        }
        state
    }

    /// Read the current temperature from the scanner and record it.
    pub fn sample(&mut self, bus: &Bus) -> Option<TempState> {
        let info = crate::smart::read_smart(&self.device);
        let c = info.temperature_c?;
        Some(self.record(bus, c, omni_core::paths::now_unix()))
    }

    /// Short text for a status bar.
    pub fn describe(&self) -> String {
        let Some(c) = self.history.latest() else {
            return "no reading".into();
        };
        let state = TempState::classify(c, self.nvme);
        let peak = self.history.peak().unwrap_or(c);
        format!("{c} °C · {} · peak {peak} °C", state.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_differ_for_nvme_and_hdd() {
        assert_eq!(TempState::classify(40, false), TempState::Cool);
        assert_eq!(TempState::classify(40, true), TempState::Cool);
        assert_eq!(TempState::classify(50, false), TempState::Warm);
        assert_eq!(TempState::classify(50, true), TempState::Cool);
        assert_eq!(TempState::classify(60, false), TempState::Hot);
        assert_eq!(TempState::classify(60, true), TempState::Warm);
        assert_eq!(TempState::classify(70, false), TempState::Critical);
        assert_eq!(TempState::classify(85, true), TempState::Critical);
    }

    #[test]
    fn hot_drives_pause_the_scan() {
        assert!(!TempState::Cool.pause_scan());
        assert!(!TempState::Warm.pause_scan());
        assert!(TempState::Hot.pause_scan());
        assert!(TempState::Critical.pause_scan());
    }

    #[test]
    fn history_is_bounded_and_summarised() {
        let mut h = TempHistory::new(3);
        for i in 0..10 {
            h.push(i as u64 * 60, 40 + i as i64);
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.latest(), Some(49));
        assert_eq!(h.peak(), Some(49));
        assert!(h.average().unwrap() > 46.0);
    }

    #[test]
    fn trend_needs_two_samples_spread_over_time() {
        let mut h = TempHistory::new(10);
        assert!(h.trend_per_hour().is_none());
        h.push(0, 40);
        assert!(h.trend_per_hour().is_none());
        h.push(3600, 50);
        let t = h.trend_per_hour().unwrap();
        assert!((t - 10.0).abs() < 0.01, "{t}");

        // Same timestamp: no trend can be computed.
        let mut h = TempHistory::new(10);
        h.push(100, 40);
        h.push(100, 45);
        assert!(h.trend_per_hour().is_none());
    }

    #[test]
    fn empty_history_reports_nothing_rather_than_zero() {
        let h = TempHistory::new(5);
        assert_eq!(h.latest(), None);
        assert_eq!(h.peak(), None);
        assert_eq!(h.average(), None);
        assert!(h.is_empty());
    }

    #[test]
    fn events_fire_only_on_a_state_change() {
        let bus = Bus::new();
        let rx = bus.subscribe();
        let mut p = Poller::new("/dev/sda", false, 10);
        p.record(&bus, 35, 0);
        p.record(&bus, 36, 60); // still Cool: no second event
        let mut events = 0;
        while rx.try_recv().is_ok() {
            events += 1;
        }
        assert_eq!(events, 1, "a stable temperature must not spam the log");

        p.record(&bus, 62, 120); // now Hot
        let mut events = 0;
        let mut detail = String::new();
        while let Ok(Event::Health { detail: d, .. }) = rx.try_recv() {
            events += 1;
            detail = d;
        }
        assert_eq!(events, 1);
        assert!(detail.contains("hot"), "{detail}");
    }

    #[test]
    fn describe_is_human_readable() {
        let mut p = Poller::new("/dev/sda", false, 10);
        assert_eq!(p.describe(), "no reading");
        p.record(&Bus::new(), 41, 0);
        let d = p.describe();
        assert!(d.contains("41"));
        assert!(d.contains("peak"));
    }

    #[test]
    fn sampling_a_missing_device_is_none_not_a_panic() {
        let mut p = Poller::new("/dev/definitely-not-here", false, 10);
        assert!(p.sample(&Bus::new()).is_none());
    }
}
