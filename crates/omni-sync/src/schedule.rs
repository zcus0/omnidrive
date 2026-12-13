//! A five-field cron expression: parse, validate, and compute the next fire time.
//!
//! Supports `*`, `N`, `A-B`, `A-B/S`, `*/S`, and comma lists — the whole
//! language people actually use. Day-of-month and day-of-week follow the POSIX
//! rule: when both are restricted, either matching is enough.

use omni_core::{Error, Result};

/// A parsed expression, one bitmask per field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub expr: String,
    minutes: u64,
    hours: u32,
    days: u32,
    months: u32,
    weekdays: u8,
    /// True when the field is `*`, which changes the dom/dow rule.
    dom_star: bool,
    dow_star: bool,
}

/// Validate without keeping the result.
pub fn validate(expr: &str) -> Result<()> {
    Schedule::parse(expr).map(|_| ())
}

/// Parse one comma list of ranges into a bitmask.
fn field(spec: &str, min: u32, max: u32, name: &str) -> Result<u64> {
    let mut mask = 0u64;
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(Error::Invalid(format!("empty {name} field")));
        }
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s
                    .parse()
                    .map_err(|_| Error::Invalid(format!("'{s}' is not a step")))?;
                if step == 0 {
                    return Err(Error::Invalid("a step of 0 never fires".into()));
                }
                (r, step)
            }
            None => (part, 1),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            let a: u32 = a
                .parse()
                .map_err(|_| Error::Invalid(format!("'{a}' is not a number")))?;
            let b: u32 = b
                .parse()
                .map_err(|_| Error::Invalid(format!("'{b}' is not a number")))?;
            if a > b {
                return Err(Error::Invalid(format!("range {a}-{b} is backwards")));
            }
            (a, b)
        } else {
            let v: u32 = range
                .parse()
                .map_err(|_| Error::Invalid(format!("'{range}' is not a number")))?;
            // `A/S` means "from A to the end, every S".
            (v, if step > 1 { max } else { v })
        };
        if lo < min || hi > max {
            return Err(Error::Invalid(format!(
                "{lo}-{hi} is outside {min}-{max} for {name}"
            )));
        }
        let mut v = lo;
        while v <= hi {
            mask |= 1u64 << v;
            v += step;
        }
    }
    if mask == 0 {
        return Err(Error::Invalid(format!("{name} matches nothing")));
    }
    Ok(mask)
}

impl Schedule {
    pub fn parse(expr: &str) -> Result<Self> {
        let parts: Vec<&str> = expr.split_whitespace().collect();
        if parts.len() != 5 {
            return Err(Error::Invalid(format!(
                "a cron expression has 5 fields (minute hour day month weekday), got {}",
                parts.len()
            )));
        }
        Ok(Self {
            expr: expr.trim().to_string(),
            minutes: field(parts[0], 0, 59, "minute")?,
            hours: field(parts[1], 0, 23, "hour")? as u32,
            days: field(parts[2], 1, 31, "day of month")? as u32,
            months: field(parts[3], 1, 12, "month")? as u32,
            weekdays: {
                let w = field(parts[4], 0, 7, "day of week")?;
                // 7 is Sunday, same as 0.
                let w = if w & (1 << 7) != 0 { w | 1 } else { w };
                (w & 0x7f) as u8
            },
            dom_star: parts[2].trim() == "*",
            dow_star: parts[4].trim() == "*",
        })
    }

    fn day_matches(&self, y: i64, mo: i64, d: i64) -> bool {
        if self.months & (1 << mo) == 0 {
            return false;
        }
        let dom = self.days & (1 << d) != 0;
        // 1970-01-01 was a Thursday (4).
        let dow = ((omni_core::hash::days_from_civil(y, mo, d) + 4).rem_euclid(7)) as u32;
        let dow_ok = self.weekdays & (1 << dow) != 0;
        match (self.dom_star, self.dow_star) {
            (true, true) => true,
            (false, true) => dom,
            (true, false) => dow_ok,
            // POSIX: when both are restricted, satisfying either is enough.
            (false, false) => dom || dow_ok,
        }
    }

    /// The next time this fires, strictly after `after` (unix seconds).
    pub fn next_after(&self, after: u64) -> Option<u64> {
        // Search minute by minute, but jump whole days when the date cannot match.
        let mut t = after - (after % 60) + 60;
        // Ten years of minutes is the hard stop; a valid expression always fires
        // well inside that (Feb 29 does, every four years).
        let limit = after + 10 * 366 * 86_400;
        while t < limit {
            let days = (t / 86_400) as i64;
            let (y, mo, d) = omni_core::hash::civil_from_days(days);
            if !self.day_matches(y, mo, d) {
                // Skip to the start of the next day.
                t = (days + 1) as u64 * 86_400;
                continue;
            }
            let rem = t % 86_400;
            let h = (rem / 3600) as u32;
            if self.hours & (1 << h) == 0 {
                t = (days as u64) * 86_400 + (h as u64 + 1) * 3600;
                continue;
            }
            let m = ((rem % 3600) / 60) as u32;
            if self.minutes & (1u64 << m) == 0 {
                t += 60;
                continue;
            }
            return Some(t);
        }
        None
    }

    /// Roughly how often it fires, for the UI.
    pub fn describe(&self) -> String {
        let parts: Vec<&str> = self.expr.split_whitespace().collect();
        if parts.len() != 5 {
            return self.expr.clone();
        }
        let (mi, h, dom, mo, dow) = (parts[0], parts[1], parts[2], parts[3], parts[4]);
        if mi == "*" && h == "*" && dom == "*" && mo == "*" && dow == "*" {
            return "every minute".into();
        }
        if h == "*" && dom == "*" && mo == "*" && dow == "*" {
            return format!("every hour at minute {mi}");
        }
        if dom == "*" && mo == "*" && dow == "*" && !h.contains(',') && !mi.contains(',') {
            return format!("daily at {h:0>2}:{mi:0>2}");
        }
        if mo == "*" && dow == "*" {
            return format!("on day {dom} of every month at {h:0>2}:{mi:0>2}");
        }
        self.expr.clone()
    }
}

/// A background thread that runs due jobs.
pub struct Scheduler {
    inner: std::sync::Arc<SchedulerInner>,
}

struct SchedulerInner {
    jobs: parking_lot::Mutex<Vec<(String, Schedule, u64)>>,
    stop: std::sync::atomic::AtomicBool,
    wake: parking_lot::Mutex<()>,
    cvar: parking_lot::Condvar,
}

impl Scheduler {
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            inner: std::sync::Arc::new(SchedulerInner {
                jobs: parking_lot::Mutex::new(Vec::new()),
                stop: std::sync::atomic::AtomicBool::new(false),
                wake: parking_lot::Mutex::new(()),
                cvar: parking_lot::Condvar::new(),
            }),
        })
    }

    /// Register a job and its next fire time.
    pub fn register(&self, id: &str, schedule: Schedule, next: u64) {
        let mut jobs = self.inner.jobs.lock();
        jobs.retain(|(j, _, _)| j != id);
        jobs.push((id.to_string(), schedule, next));
    }

    pub fn unregister(&self, id: &str) {
        self.inner.jobs.lock().retain(|(j, _, _)| j != id);
    }

    /// Jobs that are due right now, with their next fire time updated.
    pub fn take_due(&self, now: u64) -> Vec<String> {
        let mut jobs = self.inner.jobs.lock();
        let mut due = Vec::new();
        for (id, sched, next) in jobs.iter_mut() {
            if *next <= now {
                due.push(id.clone());
                *next = sched.next_after(now).unwrap_or(u64::MAX);
            }
        }
        due
    }

    pub fn next_fire(&self, id: &str) -> Option<u64> {
        self.inner
            .jobs
            .lock()
            .iter()
            .find(|(j, _, _)| j == id)
            .map(|(_, _, n)| *n)
    }

    /// Run the loop on a thread. `run_job` is called for each due job.
    pub fn start<F>(self: &std::sync::Arc<Self>, run_job: F)
    where
        F: Fn(String) + Send + 'static,
    {
        let inner = self.inner.clone();
        std::thread::spawn(move || {
            loop {
                if inner.stop.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let now = omni_core::paths::now_unix();
                let mut due = Vec::new();
                {
                    let mut jobs = inner.jobs.lock();
                    for (id, sched, next) in jobs.iter_mut() {
                        if *next <= now {
                            due.push(id.clone());
                            *next = sched.next_after(now).unwrap_or(u64::MAX);
                        }
                    }
                }
                for id in due {
                    run_job(id);
                }
                // Sleep until the next minute boundary, or a wake-up.
                let mut guard = inner.wake.lock();
                inner
                    .cvar
                    .wait_for(&mut guard, std::time::Duration::from_secs(20));
            }
        });
    }

    pub fn stop(&self) {
        self.inner
            .stop
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.inner.cvar.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(expr: &str, unix: u64) -> Option<u64> {
        Schedule::parse(expr).unwrap().next_after(unix)
    }

    #[test]
    fn rejects_malformed_expressions() {
        assert!(Schedule::parse("* * * *").is_err());
        assert!(Schedule::parse("60 * * * *").is_err());
        assert!(Schedule::parse("* 24 * * *").is_err());
        assert!(Schedule::parse("* * 0 * *").is_err());
        assert!(Schedule::parse("* * * 13 *").is_err());
        assert!(Schedule::parse("* * * * 8").is_err());
        assert!(Schedule::parse("5-1 * * * *").is_err());
        assert!(Schedule::parse("*/0 * * * *").is_err());
        assert!(validate("* * * * *").is_ok());
    }

    #[test]
    fn every_minute_advances_by_one_minute() {
        let base = 1_700_000_000 - (1_700_000_000 % 60);
        assert_eq!(at("* * * * *", base), Some(base + 60));
    }

    #[test]
    fn daily_at_a_fixed_hour() {
        // 2023-11-14T00:00:00Z
        let base = 1_699_920_000;
        let next = at("30 3 * * *", base).unwrap();
        assert_eq!(next % 86_400, 3 * 3600 + 30 * 60);
        assert!(next > base && next < base + 86_400);
    }

    #[test]
    fn steps_and_lists() {
        let base = 1_699_920_000;
        let s = Schedule::parse("0,30 * * * *").unwrap();
        assert_eq!(s.next_after(base).unwrap() % 3600 % 1800, 0);
        let s = Schedule::parse("*/15 * * * *").unwrap();
        let n = s.next_after(base).unwrap();
        assert!(n % 900 == 0, "{n}");
    }

    #[test]
    fn ranges_work() {
        let s = Schedule::parse("0 9-17 * * *").unwrap();
        let base = 1_699_920_000; // midnight
        let n = s.next_after(base).unwrap();
        let hour = (n % 86_400) / 3600;
        assert!((9..=17).contains(&hour), "{hour}");
    }

    #[test]
    fn weekday_restriction() {
        // 2023-11-14 is a Tuesday.
        let base = 1_699_920_000;
        // Sunday = 0
        let s = Schedule::parse("0 0 * * 0").unwrap();
        let n = s.next_after(base).unwrap();
        let dow = ((n / 86_400 + 4) % 7) as u32;
        assert_eq!(dow, 0);
    }

    #[test]
    fn day_of_month_or_weekday_semantics() {
        // POSIX: with both restricted, either match fires.
        let base = 1_699_920_000;
        let s = Schedule::parse("0 0 1 * 0").unwrap();
        let n = s.next_after(base).unwrap();
        let days = (n / 86_400) as i64;
        let (y, m, d) = omni_core::hash::civil_from_days(days);
        let dow = ((days + 4) % 7) as u32;
        assert!(d == 1 || dow == 0, "{y}-{m}-{d} dow={dow}");
    }

    #[test]
    fn descriptions_are_human() {
        assert_eq!(Schedule::parse("* * * * *").unwrap().describe(), "every minute");
        assert_eq!(
            Schedule::parse("30 3 * * *").unwrap().describe(),
            "daily at 03:30"
        );
    }

    #[test]
    fn scheduler_tracks_next_fire_times() {
        let s = Scheduler::new();
        let base = 1_699_920_000;
        s.register("job1", Schedule::parse("0 0 * * *").unwrap(), base + 3600);
        assert_eq!(s.next_fire("job1"), Some(base + 3600));
        assert!(s.take_due(base).is_empty());
        let due = s.take_due(base + 3600);
        assert_eq!(due, vec!["job1".to_string()]);
        // and it advanced
        assert!(s.next_fire("job1").unwrap() > base + 3600);
    }

    #[test]
    fn unregister_removes_the_job() {
        let s = Scheduler::new();
        s.register("j", Schedule::parse("* * * * *").unwrap(), 0);
        s.unregister("j");
        assert!(s.next_fire("j").is_none());
    }
}
