//! The verdict: is this disk safe to keep data on?
//!
//! Everything the scanner knows feeds one answer, with the reason spelled out so
//! a user can decide. When SMART is unavailable the verdict is `Unknown` — never
//! `Healthy`, because that would be a claim we cannot support.

use crate::smart::SmartInfo;
use crate::surface::SurfaceReport;
use crate::temperature::TempState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// No reason to worry.
    Healthy,
    /// Working, but do not keep the only copy here.
    Watch,
    /// Move data off now.
    Failing,
    /// SMART could not be read; health is simply not known.
    Unknown,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Healthy => "healthy",
            Verdict::Watch => "watch",
            Verdict::Failing => "failing",
            Verdict::Unknown => "unknown",
        }
    }

    /// Do not store the only copy of anything here.
    pub fn avoid_single_copy(self) -> bool {
        matches!(self, Verdict::Failing)
    }

    pub fn should_evacuate(self) -> bool {
        matches!(self, Verdict::Failing)
    }

    /// Sort order for a list of disks, worst first.
    pub fn severity(self) -> u8 {
        match self {
            Verdict::Failing => 0,
            Verdict::Unknown => 1,
            Verdict::Watch => 2,
            Verdict::Healthy => 3,
        }
    }
}

/// One disk's complete health picture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskHealth {
    pub device: String,
    pub model: String,
    pub serial: String,
    pub verdict: Verdict,
    pub smart: SmartInfo,
    pub scan: Option<SurfaceReport>,
    pub temperature_c: Option<i64>,
    pub temp_state: Option<TempState>,
    /// Plain-language reason for the verdict.
    pub detail: String,
    /// What the user should do.
    pub recommendation: String,
    /// Pools/clusters whose data is on this disk.
    pub memberships: Vec<String>,
    pub last_scan: u64,
}

impl DiskHealth {
    /// Build a verdict from everything known.
    pub fn assess(
        device: &str,
        smart: SmartInfo,
        scan: Option<SurfaceReport>,
        temp: Option<i64>,
        nvme: bool,
    ) -> Self {
        let temp_state = temp.map(|c| TempState::classify(c, nvme));
        let mut reasons: Vec<String> = Vec::new();
        let mut verdict = Verdict::Healthy;

        if !smart.available {
            verdict = Verdict::Unknown;
            reasons.push("SMART data is not available on this machine".into());
        } else {
            // A drive that already failed its own self-assessment is failing.
            if smart.passed == Some(false) {
                verdict = Verdict::Failing;
                reasons.push("the drive reports its own health check as FAILED".into());
            }
            if let Some(n) = smart.pending.filter(|n| *n > 0) {
                verdict = Verdict::Failing;
                reasons.push(format!("{n} sectors are pending remap (they are unreadable)"));
            }
            if let Some(n) = smart.uncorrectable.filter(|n| *n > 0) {
                verdict = Verdict::Failing;
                reasons.push(format!("{n} uncorrectable errors recorded"));
            }
            if let Some(n) = smart.reallocated.filter(|n| *n > 0) {
                if verdict != Verdict::Failing {
                    verdict = Verdict::Watch;
                }
                reasons.push(format!("{n} sectors have been reallocated (spares in use)"));
            }
            if let Some(w) = smart.wear_level.filter(|w| *w >= 90) {
                verdict = if verdict == Verdict::Healthy {
                    Verdict::Watch
                } else {
                    verdict
                };
                reasons.push(format!("{w}% of the drive's write endurance is used"));
            }
            if !smart.failing_attributes().is_empty() {
                verdict = Verdict::Failing;
                let names: Vec<&str> = smart
                    .failing_attributes()
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect();
                reasons.push(format!("attributes past their threshold: {}", names.join(", ")));
            }
            if smart.cable_suspect() {
                if verdict == Verdict::Healthy {
                    verdict = Verdict::Watch;
                }
                reasons.push("CRC errors with no reallocations — check the cable".into());
            }
        }

        // A surface scan that found unreadable or repeatedly slow regions
        // outranks a clean SMART table.
        if let Some(s) = &scan {
            if !s.bad_offsets.is_empty() {
                verdict = Verdict::Failing;
                reasons.push(format!(
                    "{} region(s) could not be read in a surface scan",
                    s.bad_offsets.len()
                ));
            } else if s.slow_offsets.len() > 4 && verdict == Verdict::Healthy {
                verdict = Verdict::Watch;
                reasons.push(format!(
                    "{} region(s) read far slower than the rest",
                    s.slow_offsets.len()
                ));
            }
        }

        if let Some(ts) = temp_state {
            if ts == TempState::Critical {
                if verdict == Verdict::Healthy {
                    verdict = Verdict::Watch;
                }
                reasons.push(format!(
                    "running at {c} °C, above the safe limit",
                    c = temp.unwrap_or(0)
                ));
            } else if ts == TempState::Hot {
                if verdict == Verdict::Healthy {
                    verdict = Verdict::Watch;
                }
                reasons.push(format!("hot: {} °C", temp.unwrap_or(0)));
            }
        }

        let detail = if reasons.is_empty() {
            match verdict {
                Verdict::Healthy => "no problems found".to_string(),
                Verdict::Unknown => "health cannot be determined".to_string(),
                _ => String::new(),
            }
        } else {
            reasons.join("; ")
        };

        let recommendation = match verdict {
            Verdict::Failing => {
                "Move your data off this disk now. Keep at least one copy elsewhere before it stops answering.".to_string()
            }
            Verdict::Watch => {
                "Keep using it, but make sure nothing important lives only here.".to_string()
            }
            Verdict::Unknown => {
                if crate::smart::smartctl_available() {
                    "SMART could not be read from this device. If it is a USB bridge, try a direct SATA connection.".to_string()
                } else {
                    "Install smartmontools to read this disk's health, e.g. sudo apt install smartmontools.".to_string()
                }
            }
            Verdict::Healthy => "Nothing to do.".to_string(),
        };

        Self {
            device: device.to_string(),
            model: smart.model.clone().unwrap_or_default(),
            serial: smart.serial.clone().unwrap_or_default(),
            verdict,
            smart,
            scan,
            temperature_c: temp,
            temp_state,
            detail,
            recommendation,
            memberships: Vec::new(),
            last_scan: 0,
        }
    }

    /// One line for a table row.
    pub fn one_line(&self) -> String {
        let mut s = format!("{} [{}]", self.device, self.verdict.label());
        if let Some(t) = self.temperature_c {
            s.push_str(&format!(" {t} °C"));
        }
        if !self.detail.is_empty() && self.verdict != Verdict::Healthy {
            s.push_str(&format!(" — {}", self.detail));
        }
        s
    }

    /// Disks that need the user's attention, worst first.
    pub fn sort_by_severity(disks: &mut [DiskHealth]) {
        disks.sort_by(|a, b| {
            a.verdict
                .severity()
                .cmp(&b.verdict.severity())
                .then_with(|| a.device.cmp(&b.device))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::SurfaceReport;

    fn healthy_smart() -> SmartInfo {
        SmartInfo {
            available: true,
            passed: Some(true),
            temperature_c: Some(38),
            reallocated: Some(0),
            pending: Some(0),
            uncorrectable: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn a_clean_drive_is_healthy() {
        let h = DiskHealth::assess("/dev/sda", healthy_smart(), None, Some(38), false);
        assert_eq!(h.verdict, Verdict::Healthy);
        assert_eq!(h.detail, "no problems found");
        assert_eq!(h.recommendation, "Nothing to do.");
    }

    #[test]
    fn no_smart_means_unknown_never_healthy() {
        let h = DiskHealth::assess("/dev/sda", SmartInfo::default(), None, None, false);
        assert_eq!(h.verdict, Verdict::Unknown);
        assert!(h.detail.contains("not available"));
        assert!(!h.recommendation.is_empty());
    }

    #[test]
    fn a_drive_that_failed_its_own_check_is_failing() {
        let mut s = healthy_smart();
        s.passed = Some(false);
        let h = DiskHealth::assess("/dev/sda", s, None, None, false);
        assert_eq!(h.verdict, Verdict::Failing);
        assert!(h.recommendation.contains("Move your data"));
        assert!(h.verdict.should_evacuate());
    }

    #[test]
    fn pending_sectors_mean_failing() {
        let mut s = healthy_smart();
        s.pending = Some(8);
        let h = DiskHealth::assess("/dev/sda", s, None, None, false);
        assert_eq!(h.verdict, Verdict::Failing);
        assert!(h.detail.contains("pending remap"));
    }

    #[test]
    fn reallocated_sectors_alone_are_a_watch() {
        let mut s = healthy_smart();
        s.reallocated = Some(3);
        let h = DiskHealth::assess("/dev/sda", s, None, None, false);
        assert_eq!(h.verdict, Verdict::Watch);
        assert!(h.detail.contains("reallocated"));
    }

    #[test]
    fn high_wear_is_a_watch() {
        let mut s = healthy_smart();
        s.wear_level = Some(94);
        let h = DiskHealth::assess("/dev/nvme0n1", s, None, None, true);
        assert_eq!(h.verdict, Verdict::Watch);
        assert!(h.detail.contains("endurance"));
    }

    #[test]
    fn a_bad_surface_scan_outranks_clean_smart() {
        let scan = SurfaceReport {
            finished: true,
            bad_offsets: vec![1024],
            ..Default::default()
        };
        let h = DiskHealth::assess("/dev/sda", healthy_smart(), Some(scan), Some(35), false);
        assert_eq!(h.verdict, Verdict::Failing);
        assert!(h.detail.contains("could not be read"));
    }

    #[test]
    fn slow_regions_are_a_watch() {
        let scan = SurfaceReport {
            finished: true,
            slow_offsets: vec![1, 2, 3, 4, 5, 6],
            ..Default::default()
        };
        let h = DiskHealth::assess("/dev/sda", healthy_smart(), Some(scan), Some(35), false);
        assert_eq!(h.verdict, Verdict::Watch);
    }

    #[test]
    fn a_critical_temperature_is_flagged() {
        let h = DiskHealth::assess("/dev/sda", healthy_smart(), None, Some(70), false);
        assert_eq!(h.verdict, Verdict::Watch);
        assert!(h.detail.contains("safe limit"));
    }

    #[test]
    fn cable_errors_are_called_out() {
        let mut s = healthy_smart();
        s.crc_errors = Some(12);
        let h = DiskHealth::assess("/dev/sda", s, None, None, false);
        assert_eq!(h.verdict, Verdict::Watch);
        assert!(h.detail.contains("cable"));
    }

    #[test]
    fn failing_attributes_are_named() {
        let mut s = healthy_smart();
        s.attributes.push(crate::smart::Attribute {
            id: 5,
            name: "Reallocated_Sector_Ct".into(),
            value: 10,
            worst: 10,
            threshold: 10,
            raw: 5,
            failing: true,
        });
        let h = DiskHealth::assess("/dev/sda", s, None, None, false);
        assert_eq!(h.verdict, Verdict::Failing);
        assert!(h.detail.contains("Reallocated_Sector_Ct"));
    }

    #[test]
    fn sorting_puts_the_worst_first() {
        let mut disks = vec![
            DiskHealth::assess("/dev/b", healthy_smart(), None, None, false),
            DiskHealth::assess("/dev/a", SmartInfo::default(), None, None, false),
            DiskHealth::assess(
                "/dev/c",
                {
                    let mut s = healthy_smart();
                    s.passed = Some(false);
                    s
                },
                None,
                None,
                false,
            ),
        ];
        DiskHealth::sort_by_severity(&mut disks);
        assert_eq!(disks[0].device, "/dev/c");
        assert_eq!(disks[1].device, "/dev/a");
        assert_eq!(disks[2].device, "/dev/b");
    }

    #[test]
    fn severity_order_is_consistent() {
        assert!(Verdict::Failing.severity() < Verdict::Watch.severity());
        assert!(Verdict::Watch.severity() < Verdict::Healthy.severity());
        assert!(!Verdict::Healthy.avoid_single_copy());
        assert!(Verdict::Failing.avoid_single_copy());
    }

    #[test]
    fn one_line_summarises() {
        let h = DiskHealth::assess("/dev/sda", healthy_smart(), None, Some(38), false);
        assert!(h.one_line().contains("/dev/sda"));
        assert!(h.one_line().contains("healthy"));
        assert!(h.one_line().contains("38"));
    }
}
