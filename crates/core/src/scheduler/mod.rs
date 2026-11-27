
//! Minimal 5-field cron + daemon. Supported subset (honest): `*`, number,
//! `*/n`, `a-b`, `a-b/n`, comma lists. No names (JAN/MON), no @daily, no seconds field.
//! Times are UTC (unix timestamps), matching how jobs are stored/tested.
use crate::sync::{SyncEngine, SyncJob};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

fn field_matches(field: &str, val: u32, min: u32, max: u32) -> bool {
    field.split(',').any(|part| {
        let (range, step) = match part.split_once('/') { Some((r, s)) => (r, s.parse::<u32>().unwrap_or(0)), None => (part, 1) };
        if step == 0 { return false; }
        let (lo, hi) = if range == "*" { (min, max) } else if let Some((a, b)) = range.split_once('-') { (a.parse::<u32>().unwrap_or(u32::MAX), b.parse::<u32>().unwrap_or(0)) } else { let v = range.parse::<u32>().unwrap_or(u32::MAX); (v, v) };
        val >= lo && val <= hi && (val - lo) % step == 0
    })
}
/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468; let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64; let yoe = (doe - doe/1460 + doe/36524 - doe/146096) / 365;
    let y = yoe as i64 + era * 400; let doy = doe - (365*yoe + yoe/4 - yoe/100);
    let mp = (5*doy + 2)/153; let d = (doy - (153*mp+2)/5 + 1) as u32; let m = if mp < 10 { mp+3 } else { mp-9 } as u32;
    (if m <= 2 { y+1 } else { y }, m, d)
}
pub fn parts_from_unix(ts: u64) -> (i64,u32,u32,u32,u32,u32) { // (y,mo,d,h,mi,dow 0=Sun)
    let days = (ts / 86400) as i64; let secs = ts % 86400;
    let (y, mo, d) = civil_from_days(days);
    let dow = ((days + 4).rem_euclid(7)) as u32; // 1970-01-01 = Thursday; +4 -> 0=Sunday base
    (y, mo, d, (secs/3600) as u32, ((secs%3600)/60) as u32, dow)
}
pub fn is_due(expr: &str, ts: u64) -> bool {
    let f: Vec<&str> = expr.trim().split_whitespace().collect();
    if f.len() != 5 { return false; }
    let (_, mo, d, h, mi, dow) = parts_from_unix(ts);
    // cron dow: both 0 and 7 mean Sunday — normalise by also testing dow+7 when field contains 7
    let dow_ok = field_matches(f[4], dow, 0, 7) || (dow == 0 && field_matches(f[4], 7, 0, 7));
    field_matches(f[0], mi, 0, 59) && field_matches(f[1], h, 0, 23) && field_matches(f[2], d, 1, 31) && field_matches(f[3], mo, 1, 12) && dow_ok
}
pub fn load_jobs(path: &Path) -> Result<Vec<SyncJob>> {
    if !path.exists() { return Ok(Vec::new()); }
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}
pub fn due_jobs(jobs: &[SyncJob], ts: u64) -> Vec<SyncJob> { jobs.iter().filter(|j| j.schedule_cron.as_deref().map(|e| is_due(e, ts)).unwrap_or(false)).cloned().collect() }
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DaemonReport { pub checked: usize, pub due: usize, pub ran: usize, pub results: Vec<String> }
pub fn run_once(jobs_path: &Path, ts: u64) -> Result<DaemonReport> {
    let jobs = load_jobs(jobs_path)?; let due = due_jobs(&jobs, ts);
    let mut rep = DaemonReport{ checked: jobs.len(), due: due.len(), ran: 0, results: Vec::new() };
    for job in &due { match SyncEngine::run(job) { Ok(r) => { rep.ran += 1; rep.results.push(format!("{}: copied={} deleted={} skipped={}", job.name, r.copied, r.deleted, r.skipped)); }, Err(e) => rep.results.push(format!("{}: ERROR {e}", job.name)) } }
    Ok(rep)
}
/// Daemon loop: tick every 30s, run each due job at most once per minute.
pub fn run_daemon(jobs_path: &Path, log_path: Option<&Path>) -> Result<()> {
    let logger = log_path.map(|p| crate::logging::Logger::new(p));
    let mut last_run: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    loop {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let minute = now / 60;
        if let Ok(jobs) = load_jobs(jobs_path) { for job in due_jobs(&jobs, now) { if last_run.get(&job.name) != Some(&minute) { last_run.insert(job.name.clone(), minute); match SyncEngine::run(&job) { Ok(r) => { if let Some(l)=&logger { let _=l.info(&format!("daemon ran {} copied={}", job.name, r.copied)); } }, Err(e) => { if let Some(l)=&logger { let _=l.log(crate::logging::Level::Error, &format!("daemon job {} failed: {e}", job.name)); } } } } } }
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}
#[cfg(test)] mod tests {
    use super::*;
    // 2024-01-01 00:00 UTC = 1704067200, a Monday.
    const MON_0000: u64 = 1704067200;
    #[test] fn due_star_and_fixed(){ assert!(is_due("* * * * *", MON_0000)); assert!(is_due("0 0 * * *", MON_0000)); assert!(!is_due("1 0 * * *", MON_0000)); assert!(is_due("0 0 1 1 *", MON_0000)); assert!(!is_due("0 0 2 1 *", MON_0000)); }
    #[test] fn due_step_range_list_dow(){ assert!(is_due("*/15 * * * *", MON_0000)); assert!(is_due("*/15 * * * *", MON_0000+900)); assert!(!is_due("*/15 * * * *", MON_0000+60)); assert!(is_due("0 0-6 * * *", MON_0000)); assert!(is_due("0,30 * * * *", MON_0000)); assert!(is_due("0 0 * * 1", MON_0000)); assert!(!is_due("0 0 * * 2", MON_0000)); assert!(is_due("0 0 * * 7", MON_0000+86400*6)); /* Sunday */ }
    #[test] fn civil_sanity(){ assert_eq!(parts_from_unix(0), (1970,1,1,0,0,4)); assert_eq!(parts_from_unix(MON_0000), (2024,1,1,0,0,1)); }
}

/// Validate a 5-field cron expression (returns the reason when invalid).
pub fn validate_cron(expr: &str) -> std::result::Result<(), String> {
    let fields: Vec<&str> = expr.trim().split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "expected 5 fields (minute hour day month weekday), got {}",
            fields.len()
        ));
    }
    let ranges = [(0u32, 59u32), (0, 23), (1, 31), (1, 12), (0, 7)];
    for (i, f) in fields.iter().enumerate() {
        let (min, max) = ranges[i];
        for part in f.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => (
                    r,
                    s.parse::<u32>().map_err(|_| format!("'{part}' has an invalid step"))?,
                ),
                None => (part, 1),
            };
            if step == 0 {
                return Err(format!("'{part}' has a step of 0"));
            }
            let (lo, hi) = if range == "*" {
                (min, max)
            } else if let Some((a, b)) = range.split_once('-') {
                (
                    a.parse::<u32>()
                        .map_err(|_| format!("'{part}' has an invalid range"))?,
                    b.parse::<u32>()
                        .map_err(|_| format!("'{part}' has an invalid range"))?,
                )
            } else {
                let v = range
                    .parse::<u32>()
                    .map_err(|_| format!("'{part}' is not a number"))?;
                (v, v)
            };
            if lo < min || hi > max || lo > hi {
                return Err(format!(
                    "'{part}' is out of range (allowed {min}-{max})"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    #[test]
    fn valid_and_invalid_expressions() {
        assert!(validate_cron("0 * * * *").is_ok());
        assert!(validate_cron("*/15 0-6 1,15 * 1-5").is_ok());
        assert!(validate_cron("0 0 * *").is_err());
        assert!(validate_cron("60 * * * *").is_err());
        assert!(validate_cron("0 25 * * *").is_err());
        assert!(validate_cron("0 0 0 * *").is_err());
    }
}
