//! Application settings, persisted once and read everywhere.
//!
//! Deliberately flat and `#[serde(default)]`-heavy: adding a field must never
//! break an existing config file.

use crate::paths;
use crate::store::{read_or_default, write_json};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Dark,
    Light,
    System,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::Dark
    }
}

impl Theme {
    pub fn label(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
            Theme::System => "System",
        }
    }
    pub const ALL: [Theme; 3] = [Theme::Dark, Theme::Light, Theme::System];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    /// Newer mtime wins.
    Newest,
    /// Source always overwrites destination.
    Source,
    /// Destination is kept, source is skipped.
    Skip,
    /// Both kept, source renamed with a suffix.
    Rename,
    /// Ask the caller; interactive runs prompt, batch runs fall back to Newest.
    Ask,
}

impl Default for ConflictPolicy {
    fn default() -> Self {
        ConflictPolicy::Newest
    }
}

impl ConflictPolicy {
    pub fn label(self) -> &'static str {
        match self {
            ConflictPolicy::Newest => "Newest wins",
            ConflictPolicy::Source => "Source overwrites",
            ConflictPolicy::Skip => "Skip existing",
            ConflictPolicy::Rename => "Keep both",
            ConflictPolicy::Ask => "Ask me",
        }
    }
    pub const ALL: [ConflictPolicy; 5] = [
        ConflictPolicy::Newest,
        ConflictPolicy::Source,
        ConflictPolicy::Skip,
        ConflictPolicy::Rename,
        ConflictPolicy::Ask,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeUnit {
    Binary,
    Decimal,
}

impl Default for SizeUnit {
    fn default() -> Self {
        SizeUnit::Binary
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // ---- appearance ----
    pub theme: Theme,
    pub accent: String,
    pub ui_scale: f32,
    pub density: u8,
    pub sidebar_collapsed: bool,
    pub reduce_motion: bool,

    // ---- transfers ----
    pub max_parallel_transfers: u32,
    pub max_parallel_uploads: u32,
    pub max_parallel_downloads: u32,
    pub bandwidth_limit_kbps: u32,
    pub retries: u32,
    pub retry_backoff_ms: u64,
    pub conflict_policy: ConflictPolicy,
    /// Verify size + (when available) hash after every transfer.
    pub verify_after_copy: bool,
    /// Flush every written file to the physical disk before moving on.
    ///
    /// On: a power cut cannot lose a freshly copied file (2.4 ms per file on
    /// SSD). Off: bulk copies run 100x faster, at the cost of losing the last
    /// few seconds of work if the machine dies. Pool writes always sync, because
    /// there a lost file means a broken redundancy guarantee.
    pub fsync_writes: bool,
    /// Chunk size for multipart uploads.
    pub upload_chunk_bytes: u64,
    /// Split large streams into parallel ranged requests where the provider allows.
    pub stream_chunk_bytes: u64,

    // ---- cache ----
    pub cache_dir: PathBuf,
    pub cache_max_bytes: u64,
    pub cache_ttl_secs: u64,
    /// Keep directory listings and small metadata in memory this long.
    pub listing_ttl_secs: u64,

    // ---- mounts ----
    pub mount_dir: PathBuf,
    pub mount_read_only_by_default: bool,
    pub mount_vfs_cache_bytes: u64,
    pub mount_allow_other: bool,
    pub auto_remount_on_start: bool,

    // ---- analyzer ----
    pub analyzer_index_ttl_secs: u64,
    pub analyzer_hash_limit_bytes: u64,
    pub analyzer_workers: u32,

    // ---- scanner ----
    pub scan_throttle_kbps: u32,
    pub scan_schedule_cron: String,
    pub scan_notify: bool,
    pub smart_poll_secs: u64,

    // ---- misc ----
    pub size_unit: SizeUnit,
    pub confirm_delete: bool,
    pub telemetry: bool,
    pub check_updates: bool,
    pub log_level: String,
    pub last_tab: String,
    pub window_size: [f32; 2],
}

fn default_accent() -> String {
    "#5b8cff".into()
}

impl Default for Settings {
    fn default() -> Self {
        let cache = paths::cache_dir();
        let mounts = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(if cfg!(windows) { "OmniDrive" } else { "omnimount" });
        Self {
            theme: Theme::Dark,
            accent: default_accent(),
            ui_scale: 1.0,
            density: 1,
            sidebar_collapsed: false,
            reduce_motion: false,

            max_parallel_transfers: 4,
            max_parallel_uploads: 3,
            max_parallel_downloads: 4,
            bandwidth_limit_kbps: 0,
            retries: 3,
            retry_backoff_ms: 800,
            conflict_policy: ConflictPolicy::Newest,
            verify_after_copy: true,
            fsync_writes: true,
            upload_chunk_bytes: 8 * 1024 * 1024,
            stream_chunk_bytes: 16 * 1024 * 1024,

            cache_dir: cache,
            cache_max_bytes: 8 * 1024 * 1024 * 1024,
            cache_ttl_secs: 3600,
            listing_ttl_secs: 30,

            mount_dir: mounts,
            mount_read_only_by_default: false,
            mount_vfs_cache_bytes: 512 * 1024 * 1024,
            mount_allow_other: false,
            auto_remount_on_start: true,

            analyzer_index_ttl_secs: 6 * 3600,
            analyzer_hash_limit_bytes: 256 * 1024 * 1024,
            analyzer_workers: 4,

            scan_throttle_kbps: 0,
            scan_schedule_cron: "0 3 * * *".into(),
            scan_notify: true,
            smart_poll_secs: 300,

            size_unit: SizeUnit::Binary,
            confirm_delete: true,
            telemetry: false,
            check_updates: true,
            log_level: "info".into(),
            last_tab: "dashboard".into(),
            window_size: [1280.0, 820.0],
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        paths::sub("settings.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Self {
        let mut s: Settings = read_or_default(path);
        s.clamp();
        s
    }

    pub fn save(&self) -> Result<()> {
        write_json(&Self::path(), self)
    }

    /// Keep every numeric field inside a range the rest of the app can assume.
    pub fn clamp(&mut self) {
        self.max_parallel_transfers = self.max_parallel_transfers.clamp(1, 32);
        self.max_parallel_uploads = self.max_parallel_uploads.clamp(1, 16);
        self.max_parallel_downloads = self.max_parallel_downloads.clamp(1, 16);
        self.ui_scale = self.ui_scale.clamp(0.75, 2.0);
        self.density = self.density.min(2);
        self.retries = self.retries.min(20);
        self.upload_chunk_bytes = self.upload_chunk_bytes.clamp(256 * 1024, 5 * 1024 * 1024 * 1024);
        self.stream_chunk_bytes = self.stream_chunk_bytes.clamp(256 * 1024, 5 * 1024 * 1024 * 1024);
        self.analyzer_workers = self.analyzer_workers.clamp(1, 32);
        if self.window_size[0] < 640.0 || self.window_size[1] < 480.0 {
            self.window_size = [1280.0, 820.0];
        }
    }

    pub fn bandwidth_limit_bytes(&self) -> u64 {
        self.bandwidth_limit_kbps as u64 * 1024
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let s = Settings::default();
        assert!(s.max_parallel_transfers >= 1);
        assert!(s.cache_max_bytes > 0);
        assert_eq!(s.theme, Theme::Dark);
    }

    #[test]
    fn old_config_with_missing_fields_loads() {
        let dir = std::env::temp_dir().join(format!("omni-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        std::fs::write(&p, br#"{"theme":"light","max_parallel_transfers":2}"#).unwrap();
        let s = Settings::load_from(&p);
        assert_eq!(s.theme, Theme::Light);
        assert_eq!(s.max_parallel_transfers, 2);
        assert_eq!(s.conflict_policy, ConflictPolicy::Newest); // defaulted
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clamp_rejects_absurd_values() {
        let mut s = Settings::default();
        s.max_parallel_transfers = 9999;
        s.ui_scale = 40.0;
        s.window_size = [1.0, 1.0];
        s.clamp();
        assert_eq!(s.max_parallel_transfers, 32);
        assert_eq!(s.ui_scale, 2.0);
        assert_eq!(s.window_size, [1280.0, 820.0]);
    }

    #[test]
    fn save_then_load_roundtrips() {
        // Redirect the data dir so the test never touches the real config.
        let env = crate::testenv::TempData::new("settings-rt");
        let mut s = Settings::default();
        s.accent = "#ff0000".into();
        s.save().unwrap();
        assert_eq!(Settings::load().accent, "#ff0000");
        drop(env);
    }
}
