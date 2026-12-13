//! The data transfer objects every front end speaks: the GUI, the CLI and the
//! local HTTP API. Keeping one wire format means a feature added for the GUI is
//! automatically scriptable, and vice versa.
//!
//! These are deliberately plain data — no behaviour, no handles — so they can be
//! serialised to JSON and sent across a thread or a socket unchanged.

use omni_core::settings::{ConflictPolicy, Theme};
use omni_vfs::BackendKind;
use serde::{Deserialize, Serialize};

/// A live or configured storage backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendDto {
    pub id: String,
    pub name: String,
    pub kind: BackendKind,
    pub enabled: bool,
    pub online: bool,
    /// Round-trip time of the last health check, in milliseconds.
    pub latency_ms: u64,
    pub space: Option<SpaceDto>,
    /// Why it is offline, when it is.
    pub error: Option<String>,
    /// Capability flags the UI uses to grey out unsupported actions.
    pub caps: CapsDto,
    pub read_only: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SpaceDto {
    pub total: u64,
    pub free: u64,
    pub used: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct CapsDto {
    pub server_side_copy: bool,
    pub ranged_read: bool,
    pub resumable_upload: bool,
    pub empty_dirs: bool,
    pub native_hash: bool,
    pub cheap_rename: bool,
    pub reports_quota: bool,
    pub rate_limited: bool,
}

/// One directory entry, as shown in the explorer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryDto {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: u64,
    pub ext: String,
    pub hash: Option<String>,
    /// Set when the file is a duplicate group member (analyzer).
    pub dup_group: Option<u32>,
}

impl From<omni_vfs::Entry> for EntryDto {
    fn from(e: omni_vfs::Entry) -> Self {
        let ext = e.extension().to_string();
        Self {
            path: e.path,
            name: e.name,
            is_dir: e.is_dir,
            size: e.size,
            modified: e.modified,
            ext,
            hash: e.hash,
            dup_group: None,
        }
    }
}

/// A directory listing plus the breadcrumb trail.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListingDto {
    pub backend: String,
    pub path: String,
    pub entries: Vec<EntryDto>,
    /// Total size of all files in this directory only (not recursive).
    pub size: u64,
    pub truncated: bool,
}

/// A pool and its state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolDto {
    pub id: String,
    pub name: String,
    pub duplication: u8,
    pub disks: Vec<PoolDiskDto>,
    pub stats: PoolStatsDto,
    pub rules: Vec<RuleDto>,
    pub mount_letter: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolDiskDto {
    pub id: String,
    pub label: String,
    pub path: String,
    pub role: String,
    pub capacity: u64,
    pub free: u64,
    pub used: u64,
    pub used_pct: f32,
    pub pool_bytes: u64,
    pub online: bool,
    pub damaged: bool,
    pub read_only: bool,
    pub quota_pct: u8,
    pub quota_bytes: u64,
    pub over_quota: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PoolStatsDto {
    pub file_count: u64,
    pub unique_bytes: u64,
    pub stored_bytes: u64,
    pub capacity: u64,
    pub free: u64,
    pub degraded_files: u64,
    pub healthy_disks: u32,
    pub total_disks: u32,
    /// Bytes that duplication/balancing would move.
    pub pending_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleDto {
    pub pattern: String,
    pub kind: String,
    pub detail: String,
    pub duplication: Option<u8>,
}

/// A cluster of cloud accounts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterDto {
    pub id: String,
    pub name: String,
    pub redundancy: u8,
    pub members: Vec<ClusterMemberDto>,
    pub total: u64,
    pub free: u64,
    pub file_count: u64,
    pub degraded_files: u64,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterMemberDto {
    pub id: String,
    pub backend: String,
    pub prefix: String,
    pub weight: u32,
    pub priority: u8,
    pub total: u64,
    pub free: u64,
    pub online: bool,
    pub read_only: bool,
}

/// A mount record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountDto {
    pub id: String,
    pub backend: String,
    pub backend_name: String,
    pub remote_path: String,
    pub mountpoint: String,
    pub read_only: bool,
    pub mounted: bool,
    pub cache_bytes: u64,
    pub started: u64,
    pub persist: bool,
    pub error: Option<String>,
}

/// A sync job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobDto {
    pub id: String,
    pub name: String,
    pub src_backend: String,
    pub src_path: String,
    pub dst_backend: String,
    pub dst_path: String,
    pub mode: String,
    pub conflict: String,
    pub schedule: String,
    pub enabled: bool,
    pub last_run: u64,
    pub last_ok: bool,
    pub last_message: String,
    pub next_run: Option<u64>,
    pub running: bool,
    pub progress: Option<ProgressDto>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ProgressDto {
    pub done: u64,
    pub total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub rate_bps: u64,
    pub eta_secs: Option<u64>,
    /// 0..1, or -1 when indeterminate.
    pub fraction: f32,
}

/// One disk's health.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskHealthDto {
    pub device: String,
    pub model: String,
    pub serial: String,
    pub verdict: String,
    pub healthy: Option<bool>,
    pub temperature_c: Option<i64>,
    pub power_on_hours: Option<u64>,
    pub reallocated: Option<u64>,
    pub pending: Option<u64>,
    pub uncorrectable: Option<u64>,
    pub wear_level: Option<u64>,
    pub detail: String,
    pub recommendation: String,
    pub scan_progress: Option<f32>,
    pub last_scan: u64,
    pub memberships: Vec<String>,
}

/// Analyzer result.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalysisDto {
    pub backend: String,
    pub root: String,
    pub file_count: u64,
    pub total_bytes: u64,
    pub by_category: Vec<BucketDto>,
    pub by_year: Vec<BucketDto>,
    pub largest: Vec<EntryDto>,
    pub duplicates: DuplicateDto,
    pub scanned_at: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketDto {
    pub label: String,
    pub bytes: u64,
    pub files: u64,
    /// 0..1 share of the total.
    pub share: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DuplicateDto {
    pub groups: u64,
    pub files: u64,
    pub reclaimable: u64,
    pub sample: Vec<DuplicateGroupDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroupDto {
    pub hash: String,
    pub size: u64,
    pub paths: Vec<String>,
    pub keep: usize,
}

/// A node in the sunburst / treemap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeNodeDto {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    pub is_dir: bool,
    /// 0..1 arc start and length, precomputed for the sunburst.
    pub arc_start: f32,
    pub arc_len: f32,
    pub depth: u8,
}

/// Everything the dashboard needs in one round trip.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardDto {
    pub backends_online: u32,
    pub backends_total: u32,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub pool_count: u32,
    pub cluster_count: u32,
    pub mount_count: u32,
    pub job_count: u32,
    pub file_count: u64,
    pub dup_reclaimable: u64,
    pub degraded_files: u64,
    pub disks_at_risk: u32,
    pub recent: Vec<RecentDto>,
    pub activity: Vec<ActivityDto>,
    pub alerts: Vec<AlertDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentDto {
    pub backend: String,
    pub backend_name: String,
    pub path: String,
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityDto {
    /// Seconds since the epoch, bucketed to the hour.
    pub at: u64,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertDto {
    pub tone: String,
    pub title: String,
    pub detail: String,
    pub action: Option<String>,
}

/// Search hit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHitDto {
    pub backend: String,
    pub backend_name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: u64,
    /// Snippet with the match highlighted by `[[ ]]` markers.
    pub highlight: String,
}

/// What the app tells you about itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppInfoDto {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub data_dir: String,
    pub cache_dir: String,
    pub config_path: String,
    pub fuse_available: bool,
    pub smartctl_available: bool,
    pub backends: Vec<BackendKind>,
    pub uptime_secs: u64,
}

/// A saved settings snapshot (mirrors `omni_core::Settings` for the wire).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsDto {
    pub theme: Theme,
    pub accent: String,
    pub ui_scale: f32,
    pub density: u8,
    pub reduce_motion: bool,
    pub max_parallel_transfers: u32,
    pub bandwidth_limit_kbps: u32,
    pub retries: u32,
    pub conflict_policy: ConflictPolicy,
    pub verify_after_copy: bool,
    pub upload_chunk_bytes: u64,
    pub cache_dir: String,
    pub cache_max_bytes: u64,
    pub mount_dir: String,
    pub mount_read_only: bool,
    pub analyzer_index_ttl_secs: u64,
    pub scan_throttle_kbps: u32,
    pub log_level: String,
    pub size_unit: omni_core::settings::SizeUnit,
}

/// A message a front end sends to the service layer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Info,
    Dashboard,
    ListBackends,
    /// Add a provider; `creds` is never returned by the server again.
    AddBackend {
        config: omni_vfs::ProviderConfig,
        creds: omni_vfs::Credentials,
    },
    RemoveBackend { id: String },
    TestBackend { id: String },
    BackendSpace { id: String },

    List { backend: String, path: String },
    Stat { backend: String, path: String },
    Mkdir { backend: String, path: String },
    Delete { backend: String, paths: Vec<String> },
    Rename { backend: String, from: String, to: String },
    /// Copy between any two backends, in the background.
    Copy {
        src_backend: String,
        src_path: String,
        dst_backend: String,
        dst_path: String,
        mode: String,
        conflict: String,
    },
    Search { query: String },

    ListPools,
    CreatePool { name: String, disk_paths: Vec<String>, duplication: u8 },
    DeletePool { id: String },
    PoolAddDisk { id: String, path: String },
    PoolRemoveDisk { id: String, disk: String },
    PoolVerify { id: String },
    PoolRepair { id: String },
    PoolBalancePlan { id: String },
    PoolBalanceApply { id: String },
    PoolDuplicate { id: String },
    PoolEvacuate { id: String, disk: String },
    PoolSetDuplication { id: String, duplication: u8 },
    PoolSetQuota { id: String, disk: String, pct: u8, bytes: u64 },

    ListClusters,
    CreateCluster { name: String, backends: Vec<String>, redundancy: u8 },
    DeleteCluster { id: String },
    ClusterRebalance { id: String },

    ListMounts,
    Mount { backend: String, path: String, mountpoint: String, read_only: bool, persist: bool },
    Unmount { id: String },

    Analyze { backend: String, path: String, refresh: bool },
    Duplicates { backend: String, path: String },
    CleanupDuplicates { backend: String, paths: Vec<String> },

    ListJobs,
    CreateJob {
        name: String,
        src_backend: String,
        src_path: String,
        dst_backend: String,
        dst_path: String,
        mode: String,
        conflict: String,
        schedule: String,
    },
    DeleteJob { id: String },
    RunJob { id: String, dry_run: bool },
    CancelJob { id: String },

    DiskHealth,
    StartSurfaceScan { disk: String },
    CancelSurfaceScan { disk: String },

    GetSettings,
    SetSettings { settings: SettingsDto },
    CancelAll,
    RefreshAll,
}

/// A reply. Errors carry a machine code so the UI can branch on them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    Ack,
    Info { info: AppInfoDto },
    Dashboard { dashboard: DashboardDto },
    Backends { backends: Vec<BackendDto> },
    Space { space: SpaceDto },
    Listing { listing: ListingDto },
    Entry { entry: EntryDto },
    Pools { pools: Vec<PoolDto> },
    Clusters { clusters: Vec<ClusterDto> },
    Mounts { mounts: Vec<MountDto> },
    Analysis { analysis: AnalysisDto },
    Tree { nodes: Vec<TreeNodeDto> },
    Jobs { jobs: Vec<JobDto> },
    Disks { disks: Vec<DiskHealthDto> },
    Search { hits: Vec<SearchHitDto> },
    Settings { settings: SettingsDto },
    Error { code: String, message: String },
}

impl Reply {
    pub fn err(e: &omni_core::Error) -> Self {
        Reply::Error {
            code: e.code().to_string(),
            message: e.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_roundtrip_through_json() {
        let r = Reply::Backends {
            backends: vec![BackendDto {
                id: "b1".into(),
                name: "Drive".into(),
                kind: BackendKind::GoogleDrive,
                enabled: true,
                online: true,
                latency_ms: 42,
                space: Some(SpaceDto {
                    total: 100,
                    free: 40,
                    used: 60,
                }),
                error: None,
                caps: CapsDto::default(),
                read_only: false,
            }],
        };
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.contains("\"kind\":\"backends\""));
        let back: Reply = serde_json::from_str(&s).unwrap();
        match back {
            Reply::Backends { backends } => assert_eq!(backends[0].name, "Drive"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn commands_roundtrip_through_json() {
        let c = Command::Copy {
            src_backend: "a".into(),
            src_path: "x".into(),
            dst_backend: "b".into(),
            dst_path: "y".into(),
            mode: "mirror".into(),
            conflict: "newest".into(),
        };
        let s = serde_json::to_string(&c).unwrap();
        assert!(s.contains("\"cmd\":\"copy\""));
        let back: Command = serde_json::from_str(&s).unwrap();
        assert!(matches!(back, Command::Copy { .. }));
    }

    #[test]
    fn entries_convert_with_extension() {
        let e = omni_vfs::Entry::file("a/b.MKV", 5);
        let d: EntryDto = e.into();
        assert_eq!(d.ext, "MKV");
        assert_eq!(d.name, "b.MKV");
        assert!(d.dup_group.is_none());
    }
}
