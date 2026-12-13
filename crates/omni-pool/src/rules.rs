//! Placement rules: which file goes where, and how many copies it gets.
//!
//! Rules are compiled from the saved config into a matcher once, and evaluated
//! with "first match wins" ordering. A user edits rules through the UI; the
//! engine only ever sees the compiled form.

use omni_core::glob;
use serde::{Deserialize, Serialize};

/// Which side of a size comparison the file must fall on.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SizeRange {
    pub min: u64,
    pub max: u64,
}

impl Default for SizeRange {
    fn default() -> Self {
        Self {
            min: 0,
            max: u64::MAX,
        }
    }
}

impl SizeRange {
    /// Files at or below this are "small": cache disks get priority for them.
    pub const SMALL_FILE: u64 = 1024 * 1024 * 1024;

    pub fn contains(&self, size: u64) -> bool {
        size >= self.min && size <= self.max
    }

    pub fn is_unbounded(&self) -> bool {
        self.min == 0 && self.max == u64::MAX
    }

    /// Human text for the rules table.
    pub fn describe(&self) -> String {
        match (self.min, self.max) {
            (0, u64::MAX) => "any size".into(),
            (m, u64::MAX) => format!("≥ {}", omni_core::fmt::bytes(m)),
            (0, x) => format!("≤ {}", omni_core::fmt::bytes(x)),
            (m, x) => format!(
                "{} – {}",
                omni_core::fmt::bytes(m),
                omni_core::fmt::bytes(x)
            ),
        }
    }
}

/// Send files matching a pattern to specific disks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacementRule {
    /// Glob against the pool-relative path, e.g. `Movies/**/*.mkv`.
    pub pattern: String,
    /// Disks this rule applies to, in preference order.
    #[serde(default)]
    pub disk_ids: Vec<String>,
    /// Never place matching files on these disks.
    #[serde(default)]
    pub exclude_disk_ids: Vec<String>,
    #[serde(default)]
    pub size: SizeRange,
    /// Overrides the pool default for matching files.
    #[serde(default)]
    pub duplication: Option<u8>,
    /// Disabled rules stay visible but do nothing.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl PlacementRule {
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            disk_ids: Vec::new(),
            exclude_disk_ids: Vec::new(),
            size: SizeRange::default(),
            duplication: None,
            enabled: true,
        }
    }

    pub fn to_disks(mut self, ids: &[&str]) -> Self {
        self.disk_ids = ids.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn exclude(mut self, ids: &[&str]) -> Self {
        self.exclude_disk_ids = ids.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn sized(mut self, min: u64, max: u64) -> Self {
        self.size = SizeRange { min, max };
        self
    }

    pub fn with_duplication(mut self, d: u8) -> Self {
        self.duplication = Some(d);
        self
    }

    /// Does this rule apply to this file?
    pub fn matches(&self, path: &str, size: u64) -> bool {
        self.enabled && self.size.contains(size) && glob::match_path(&self.pattern, path)
    }

    /// One-line description for the rules table.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.disk_ids.is_empty() {
            parts.push(format!("on {}", self.disk_ids.join(", ")));
        }
        if !self.exclude_disk_ids.is_empty() {
            parts.push(format!("not on {}", self.exclude_disk_ids.join(", ")));
        }
        if !self.size.is_unbounded() {
            parts.push(self.size.describe());
        }
        if let Some(d) = self.duplication {
            parts.push(format!("x{d} copies"));
        }
        if parts.is_empty() {
            "no constraint".into()
        } else {
            parts.join(" · ")
        }
    }
}

/// A per-folder copy count override.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderRule {
    /// Path prefix, always stored with a trailing slash for clarity.
    pub prefix: String,
    pub duplication: u8,
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl FolderRule {
    pub fn new(prefix: impl Into<String>, duplication: u8) -> Self {
        let mut p = prefix.into();
        if !p.ends_with('/') && !p.is_empty() {
            p.push('/');
        }
        Self {
            prefix: p,
            duplication: duplication.clamp(1, 3),
            enabled: true,
        }
    }

    pub fn matches(&self, path: &str) -> bool {
        self.enabled && (self.prefix.is_empty() || path.starts_with(&self.prefix))
    }
}

/// All the rules for one pool.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleSet {
    #[serde(default)]
    pub placement: Vec<PlacementRule>,
    #[serde(default)]
    pub folder_rules: Vec<FolderRule>,
}

impl RuleSet {
    /// The copy count for a file: per-folder rule, then a placement rule, then
    /// the pool default — first match wins at each level.
    pub fn duplication_for(&self, path: &str, size: u64, default: u8) -> u8 {
        if let Some(f) = self.folder_rules.iter().find(|r| r.matches(path)) {
            return f.duplication;
        }
        if let Some(p) = self
            .placement
            .iter()
            .find(|r| r.matches(path, size))
            .and_then(|r| r.duplication)
        {
            return p;
        }
        default
    }

    /// Disks a file should prefer, in order.
    pub fn preferred_disks(&self, path: &str, size: u64) -> Vec<String> {
        self.placement
            .iter()
            .find(|r| r.matches(path, size) && !r.disk_ids.is_empty())
            .map(|r| r.disk_ids.clone())
            .unwrap_or_default()
    }

    /// Disks a file must never be placed on.
    pub fn excluded_disks(&self, path: &str, size: u64) -> Vec<String> {
        let mut out = Vec::new();
        for r in self.placement.iter().filter(|r| r.matches(path, size)) {
            out.extend(r.exclude_disk_ids.iter().cloned());
        }
        out.sort();
        out.dedup();
        out
    }

    /// Keep rules in a stable, meaningful order so the UI never jumps around.
    pub fn sort(&mut self) {
        // More specific patterns first: longer pattern wins, then alphabetical.
        self.placement.sort_by(|a, b| {
            b.pattern
                .len()
                .cmp(&a.pattern.len())
                .then_with(|| a.pattern.cmp(&b.pattern))
        });
        self.folder_rules.sort_by(|a, b| {
            b.prefix
                .len()
                .cmp(&a.prefix.len())
                .then_with(|| a.prefix.cmp(&b.prefix))
        });
    }

    /// Reject a rule set that can never work, before it is saved.
    pub fn validate(&self, disk_ids: &[String]) -> omni_core::Result<()> {
        for r in &self.placement {
            if r.pattern.trim().is_empty() {
                return Err(omni_core::Error::Invalid(
                    "a placement rule needs a pattern".into(),
                ));
            }
            for id in r.disk_ids.iter().chain(r.exclude_disk_ids.iter()) {
                if !disk_ids.contains(id) {
                    return Err(omni_core::Error::Invalid(format!(
                        "rule '{}' names unknown disk '{id}'",
                        r.pattern
                    )));
                }
            }
            if r.disk_ids.len() == 1 && r.disk_ids.len() as u8 > 1 {
                // unreachable, kept for clarity of intent
            }
            if r.size.min > r.size.max {
                return Err(omni_core::Error::Invalid(format!(
                    "rule '{}' has an empty size range",
                    r.pattern
                )));
            }
            if let Some(d) = r.duplication {
                if !(1..=3).contains(&d) {
                    return Err(omni_core::Error::Invalid(format!(
                        "rule '{}' asks for {d} copies; only 1–3 is supported",
                        r.pattern
                    )));
                }
            }
        }
        for f in &self.folder_rules {
            if !(1..=3).contains(&f.duplication) {
                return Err(omni_core::Error::Invalid(format!(
                    "folder '{}' asks for {} copies; only 1–3 is supported",
                    f.prefix, f.duplication
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_range_matching() {
        let r = SizeRange {
            min: 100,
            max: 200,
        };
        assert!(!r.contains(99));
        assert!(r.contains(100));
        assert!(r.contains(200));
        assert!(!r.contains(201));
        assert!(SizeRange::default().contains(u64::MAX));
        assert_eq!(SizeRange::default().describe(), "any size");
        assert!(r.describe().contains("100 B"));
    }

    #[test]
    fn placement_rules_match_by_glob_and_size() {
        let r = PlacementRule::new("Movies/**").sized(0, 10);
        assert!(r.matches("Movies/2019/a.mkv", 5));
        assert!(!r.matches("Movies/2019/a.mkv", 50));
        assert!(!r.matches("Music/a.mp3", 5));
        assert!(r.matches("Movies/b.mkv", 5));
    }

    #[test]
    fn disabled_rules_do_nothing() {
        let mut r = PlacementRule::new("**");
        assert!(r.matches("a", 1));
        r.enabled = false;
        assert!(!r.matches("a", 1));
    }

    #[test]
    fn rule_descriptions_are_readable() {
        let r = PlacementRule::new("**")
            .to_disks(&["d1", "d2"])
            .sized(0, 1024)
            .with_duplication(2);
        let d = r.describe();
        assert!(d.contains("on d1, d2"));
        assert!(d.contains("1.00 KiB"));
        assert!(d.contains("x2 copies"));
        assert_eq!(PlacementRule::new("**").describe(), "no constraint");
    }

    #[test]
    fn duplication_resolution_order() {
        let mut set = RuleSet::default();
        set.placement
            .push(PlacementRule::new("**/*.iso").with_duplication(1));
        set.folder_rules.push(FolderRule::new("photos", 3));

        // folder rule beats the placement rule
        assert_eq!(set.duplication_for("photos/a.iso", 10, 2), 3);
        // placement rule beats the default
        assert_eq!(set.duplication_for("isos/a.iso", 10, 2), 1);
        // default when nothing matches
        assert_eq!(set.duplication_for("docs/a.txt", 10, 2), 2);
    }

    #[test]
    fn folder_prefixes_get_a_trailing_slash() {
        let f = FolderRule::new("photos", 2);
        assert_eq!(f.prefix, "photos/");
        assert!(f.matches("photos/2019/a.jpg"));
        assert!(!f.matches("photos2/a.jpg"));
    }

    #[test]
    fn exclusions_accumulate_from_every_matching_rule() {
        let mut set = RuleSet::default();
        set.placement
            .push(PlacementRule::new("**/*.tmp").exclude(&["d3"]));
        set.placement
            .push(PlacementRule::new("**").exclude(&["d4"]));
        let ex = set.excluded_disks("a/b.tmp", 1);
        assert!(ex.contains(&"d3".to_string()));
        assert!(ex.contains(&"d4".to_string()));
        // non-matching pattern contributes nothing on its own
        let ex = set.excluded_disks("a/b.txt", 1);
        assert!(!ex.contains(&"d3".to_string()));
        assert!(ex.contains(&"d4".to_string()));
    }

    #[test]
    fn validation_catches_broken_rules() {
        let disks = vec!["d1".to_string()];
        let mut set = RuleSet::default();
        set.placement.push(PlacementRule::new(""));
        assert!(set.validate(&disks).is_err());

        let mut set = RuleSet::default();
        set.placement.push(PlacementRule::new("**").to_disks(&["nope"]));
        assert!(set.validate(&disks).is_err());

        let mut set = RuleSet::default();
        set.placement.push(PlacementRule::new("**").with_duplication(5));
        assert!(set.validate(&disks).is_err());

        let mut set = RuleSet::default();
        set.placement
            .push(PlacementRule::new("**").sized(100, 50));
        assert!(set.validate(&disks).is_err());

        let mut set = RuleSet::default();
        set.placement.push(PlacementRule::new("**").to_disks(&["d1"]));
        assert!(set.validate(&disks).is_ok());
    }

    #[test]
    fn sorting_is_stable_and_specific_first() {
        let mut set = RuleSet::default();
        set.placement.push(PlacementRule::new("**"));
        set.placement.push(PlacementRule::new("Movies/**/*.mkv"));
        set.placement.push(PlacementRule::new("Movies/**"));
        set.sort();
        assert_eq!(set.placement[0].pattern, "Movies/**/*.mkv");
        assert_eq!(set.placement.last().unwrap().pattern, "**");
    }
}
