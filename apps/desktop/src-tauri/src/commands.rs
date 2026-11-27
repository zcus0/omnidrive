//! Tauri command surface — every UI action of the desktop app.
//!
//! Conventions:
//! * structured data is returned as `serde_json::Value`;
//! * every command returns `Result<_, String>` so the UI can show the error.

use crate::state::{AppState, TaskProgress};
use omnidrive_core::analyzer::Analysis;
use omnidrive_core::cluster::{ClusterConfig, ClusterMember, ClusterStore};
use omnidrive_core::drive::{self, MountKind};
use omnidrive_core::explorer;
use omnidrive_core::fsutil;
use omnidrive_core::license::{self, Feature, FeatureGate};
use omnidrive_core::pool::store::PoolStore;
use omnidrive_core::pool::{PlacementRule, Pool, PoolDisk};
use omnidrive_core::scanner;
use omnidrive_core::sources::{self, Source, SourceKind, SourceStore};
use omnidrive_core::sync::{ConflictRule, JobConfig, JobStore, SyncJob, SyncMode};
use omnidrive_core::{logging, store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn lic_paths() -> (PathBuf, PathBuf) {
    let d = license::default_data_dir();
    (d.join("license.json"), d.join("trial.json"))
}

/// Effective license (license key, else trial, else free).
pub fn effective_license() -> license::EffectiveLicense {
    let (lp, tp) = lic_paths();
    license::resolve_effective(&lp, &tp, now())
}

fn gate() -> FeatureGate {
    FeatureGate::new(effective_license().tier)
}

fn require(feature: Feature) -> Result<(), String> {
    gate().require(feature).map_err(|e| e.to_string())
}

fn pool_store() -> PoolStore {
    PoolStore::new()
}

// ---------------------------------------------------------------- app / info

#[tauri::command]
pub fn app_info() -> Result<Value, String> {
    let eff = effective_license();
    let f = license::features_for(eff.tier);
    let l = license::limits_for(eff.tier);
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": store::data_dir().to_string_lossy(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "tier": eff.tier.as_str(),
        "source": eff.source,
        "expiry_unix": eff.expiry_unix,
        "device_limit": eff.device_limit,
        "features": {
            "encryption": f.encryption,
            "scheduler": f.scheduler,
            "sync_full": f.sync_full,
            "analyzer_write": f.analyzer_write,
            "hybrid_pool": f.hybrid_pool,
            "remote_control": f.remote_control,
            "logs": f.logs,
            "priority_updates": f.priority_updates,
        },
        "limits": {
            "max_accounts_per_provider": l.max_accounts_per_provider,
            "max_simultaneous_transfers": l.max_simultaneous_transfers,
            "max_pools": l.max_pools,
            "max_clusters": l.max_clusters,
            "max_accounts_per_cluster": l.max_accounts_per_cluster,
            "max_mounts": l.max_mounts,
            "max_devices": l.max_devices,
            "analyzer_read_only": l.analyzer_read_only,
        },
        "rclone_available": sources::rclone_available(),
        "smartctl_available": scanner::smartctl_available(),
        "mount_backend": if cfg!(target_os = "windows") { "DefineDosDevice (built into Windows)" } else { "symlink" },
    }))
}

/// Dashboard data: capacity, pools, alerts.
#[tauri::command]
pub fn dashboard() -> Result<Value, String> {
    let pools = pool_store().list();
    let mut total = 0u64;
    let mut used = 0u64;
    let mut files = 0usize;
    let mut degraded = 0usize;
    let mut alerts: Vec<Value> = Vec::new();
    let mut pool_rows = Vec::new();

    for p in &pools {
        let s = p.stats();
        total += s.capacity_bytes;
        used += s.stored_bytes;
        files += s.file_count;
        degraded += s.degraded_files;
        if s.degraded_files > 0 {
            alerts.push(json!({
                "level": "warn",
                "title": format!("{} has {} file(s) below the duplication level", p.name, s.degraded_files),
                "action": "verify",
            }));
        }
        for d in &p.disks {
            if d.damaged {
                alerts.push(json!({
                    "level": "error",
                    "title": format!("Disk {} of {} is marked as damaged", d.label, p.name),
                    "action": "scanner",
                }));
            }
        }
        pool_rows.push(pool_dto(p));
    }

    Ok(json!({
        "capacity_bytes": total,
        "used_bytes": used,
        "free_bytes": total.saturating_sub(used),
        "file_count": files,
        "degraded_files": degraded,
        "pool_count": pools.len(),
        "pools": pool_rows,
        "mounts": drive::list_mounts(),
        "alerts": alerts,
    }))
}

// -------------------------------------------------------------------- pools

fn disk_dto(pool: &Pool, d: &PoolDisk) -> Value {
    let total = d.total_space();
    let free = d.free_space();
    let used = d.used_by_pool(&pool.id);
    let quota_limit = d.quota_limit();
    json!({
        "id": d.id,
        "label": d.label,
        "path": d.path.to_string_lossy(),
        "damaged": d.damaged,
        "read_only": d.read_only,
        "offline": d.offline || !d.is_online(),
        "total_bytes": total,
        "free_bytes": free,
        "used_bytes": used,
        "used_pct": fsutil::pct(used.saturating_add(total.saturating_sub(free)), total),
        "pool_bytes": used,
        "quota_pct": d.quota_pct,
        "quota_bytes": d.quota_bytes,
        "quota_limit_bytes": quota_limit,
        "over_quota": d.over_quota(&pool.id),
    })
}

fn pool_dto(pool: &Pool) -> Value {
    let stats = pool.stats();
    json!({
        "id": pool.id,
        "name": pool.name,
        "duplication": pool.duplication_level(),
        "rules": pool.rules,
        "created_unix": pool.created_unix,
        "disks": pool.disks.iter().map(|d| disk_dto(pool, d)).collect::<Vec<_>>(),
        "stats": {
            "file_count": stats.file_count,
            "unique_bytes": stats.unique_bytes,
            "stored_bytes": stats.stored_bytes,
            "capacity_bytes": stats.capacity_bytes,
            "free_bytes": stats.free_bytes,
            "degraded_files": stats.degraded_files,
            "healthy_disks": stats.healthy_disks,
            "total_disks": stats.total_disks,
        },
    })
}

#[tauri::command]
pub fn pool_list() -> Result<Value, String> {
    Ok(json!(pool_store()
        .list()
        .iter()
        .map(pool_dto)
        .collect::<Vec<_>>()))
}

#[tauri::command]
pub fn pool_get(pool_id: String) -> Result<Value, String> {
    let p = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    Ok(pool_dto(&p))
}

#[tauri::command]
pub fn pool_create(
    name: String,
    disks: Vec<Value>,
    duplication: Option<usize>,
) -> Result<Value, String> {
    let limits = license::limits_for(effective_license().tier);
    if let Some(max) = limits.max_pools {
        let current = pool_store().list().len();
        if current >= max {
            return Err(format!(
                "your tier allows {max} pool(s) — upgrade to add more"
            ));
        }
    }
    if disks.is_empty() {
        return Err("a pool needs at least one folder".into());
    }
    let mut pool = Pool::new(name);
    pool.duplication = duplication.unwrap_or(1).clamp(1, 3);
    for (i, d) in disks.iter().enumerate() {
        let path = d
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or("each disk needs a path")?;
        let label = d
            .get("label")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("Disk {}", i + 1));
        let id = d
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("d{i}"));
        pool.add_disk(id, label, path).map_err(|e| e.to_string())?;
    }
    pool.write_manifests().map_err(|e| e.to_string())?;
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    Ok(pool_dto(&pool))
}

#[tauri::command]
pub fn pool_delete(pool_id: String) -> Result<Value, String> {
    pool_store().delete_pool(&pool_id).map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": pool_id }))
}

#[tauri::command]
pub fn pool_add_disk(
    pool_id: String,
    disk_id: String,
    label: String,
    path: String,
) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    pool.add_disk(disk_id, label, path)
        .map_err(|e| e.to_string())?;
    pool.write_manifests().map_err(|e| e.to_string())?;
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    // hot swap: keep a mounted merged filesystem in sync with the new disk set
    let remounted = omnidrive_core::drive::remount_merged(&pool_id).unwrap_or(false);
    let mut dto = pool_dto(&pool);
    dto["remounted"] = json!(remounted);
    Ok(dto)
}

#[tauri::command]
pub fn pool_remove_disk(pool_id: String, disk_id: String, migrate: Option<bool>) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    // StableBit behaviour: files of a removed disk are moved to the
    // remaining disks, nothing is left behind.
    let mut moved = 0usize;
    if migrate.unwrap_or(true) && pool.disks.len() > 1 {
        moved = pool.migrate_disk_files(&disk_id).map_err(|e| e.to_string())?;
    }
    pool.remove_disk(&disk_id);
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    // hot swap: the merged filesystem follows the new disk set
    let remounted = omnidrive_core::drive::remount_merged(&pool_id).unwrap_or(false);
    Ok(json!({ "pool": pool_dto(&pool), "moved": moved, "remounted": remounted }))
}

/// Is the WinFsp runtime installed (needed for a real merged drive on Windows)?
#[tauri::command]
pub fn winfsp_status() -> Result<Value, String> {
    Ok(json!({ "installed": omnidrive_core::winfsp::installed() }))
}

/// Install the WinFsp runtime (one elevated step; the app itself stays a
/// per-user install).
#[tauri::command]
pub fn winfsp_install() -> Result<Value, String> {
    omnidrive_core::winfsp::install().map_err(|e| e.to_string())?;
    Ok(json!({ "installed": omnidrive_core::winfsp::installed() }))
}

/// Mount a pool as a real merged filesystem (rclone union + WinFsp/FUSE).
#[tauri::command]
pub fn pool_mount_merged(pool_id: String, letter: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let rec = omnidrive_core::drive::mount_merged(&pool, &letter).map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(rec).map_err(|e| e.to_string())?)
}

/// Stop a merged mount.
#[tauri::command]
pub fn pool_unmount_merged(letter: String) -> Result<Value, String> {
    omnidrive_core::drive::unmount_merged(&letter).map_err(|e| e.to_string())?;
    Ok(json!({ "unmounted": letter }))
}

/// Re-check which member disks are reachable and refresh the merged mount.
///
/// Called when the user opens the pool page: a disk that was unplugged is
/// marked offline and the mounted filesystem is rebuilt from the disks that
/// are still reachable — the remaining disk keeps working normally.
#[tauri::command]
pub fn pool_refresh_health(pool_id: String) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    pool.refresh_offline_flags();
    let _ = pool_store().save_pool(&pool);
    let remounted = omnidrive_core::drive::remount_merged(&pool_id).unwrap_or(false);
    Ok(json!({ "pool": pool_dto(&pool), "remounted": remounted }))
}

/// Set the drive usage limiter for one disk (percent and/or absolute bytes).
#[tauri::command]
pub fn pool_set_quota(
    pool_id: String,
    disk_id: String,
    quota_pct: Option<u8>,
    quota_bytes: Option<u64>,
) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    if let Some(d) = pool.disk_mut(&disk_id) {
        if let Some(p) = quota_pct {
            d.quota_pct = p.min(100);
        }
        if let Some(b) = quota_bytes {
            d.quota_bytes = b;
        }
    } else {
        return Err(format!("disk '{disk_id}' not found"));
    }
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    Ok(pool_dto(&pool))
}

/// Move the files of one disk to the other disks of the pool.
#[tauri::command]
pub fn pool_migrate_disk(pool_id: String, disk_id: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let moved = pool.migrate_disk_files(&disk_id).map_err(|e| e.to_string())?;
    Ok(json!({ "moved": moved }))
}

/// Move files away from disks that exceeded their quota.
#[tauri::command]
pub fn pool_enforce_quotas(pool_id: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let moved = pool.enforce_quotas().map_err(|e| e.to_string())?;
    Ok(json!({ "moved": moved }))
}

/// Per-folder duplication rules (longest prefix wins).
#[tauri::command]
pub fn pool_set_folder_rules(pool_id: String, rules: Vec<Value>) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let mut parsed: Vec<omnidrive_core::pool::FolderRule> = Vec::new();
    for r in rules {
        let prefix = r
            .get("prefix")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if prefix.is_empty() {
            continue;
        }
        let duplication = r.get("duplication").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        parsed.push(omnidrive_core::pool::FolderRule {
            prefix,
            duplication: duplication.clamp(1, 3),
        });
    }
    pool.folder_rules = parsed;
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    Ok(pool_dto(&pool))
}

#[tauri::command]
pub fn pool_set_duplication(pool_id: String, duplication: usize) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    pool.duplication = duplication.clamp(1, 3);
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    Ok(pool_dto(&pool))
}

#[tauri::command]
pub fn pool_set_rules(pool_id: String, rules: Vec<Value>) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let mut parsed: Vec<PlacementRule> = Vec::new();
    for r in rules {
        let pattern = r
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or("each rule needs a pattern")?
            .to_string();
        let disk_ids = r
            .get("disk_ids")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let min_size = r.get("min_size").and_then(|v| v.as_u64()).unwrap_or(0);
        let max_size = r.get("max_size").and_then(|v| v.as_u64()).unwrap_or(0);
        let folder = r
            .get("folder")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        parsed.push(PlacementRule {
            pattern,
            disk_ids,
            min_size,
            max_size,
            folder,
        });
    }
    pool.rules = parsed;
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    Ok(pool_dto(&pool))
}

#[tauri::command]
pub fn pool_files(pool_id: String, prefix: Option<String>) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let files = pool.list_files(prefix.unwrap_or_default().as_str());
    Ok(json!(files))
}

#[tauri::command]
pub fn pool_verify(pool_id: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    Ok(serde_json::to_value(pool.verify()).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub fn pool_repair(pool_id: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let repaired = pool.repair().map_err(|e| e.to_string())?;
    Ok(json!({ "repaired": repaired }))
}

#[tauri::command]
pub fn pool_rebalance(pool_id: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let moved = pool.rebalance().map_err(|e| e.to_string())?;
    Ok(json!({ "moved": moved }))
}

#[tauri::command]
pub fn pool_delete_file(pool_id: String, path: String) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let removed = pool.delete_file(&path).map_err(|e| e.to_string())?;
    Ok(json!({ "removed": removed }))
}

/// Import a file that already exists on this machine into the pool.
#[tauri::command]
pub fn pool_import(pool_id: String, src_path: String, rel_path: Option<String>) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let src = PathBuf::from(&src_path);
    if !src.is_file() {
        return Err(format!("{src_path} is not a file"));
    }
    let rel = rel_path
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| {
            src.file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| "import.bin".into())
        });
    let targets = pool.import_file(&rel, &src).map_err(|e| e.to_string())?;
    Ok(json!({ "path": rel, "copies": targets }))
}

// ------------------------------------------------------------------- drives

#[tauri::command]
pub fn drive_list() -> Result<Value, String> {
    Ok(json!({
        "mounts": drive::list_mounts(),
        "free_letters": drive::free_letters(),
        "system_letters": drive::system_letters(),
    }))
}

#[tauri::command]
pub fn drive_mount(letter: String, path: String, label: Option<String>) -> Result<Value, String> {
    let rec = drive::mount_folder(
        &letter,
        Path::new(&path),
        &label.unwrap_or_else(|| path.clone()),
    )
    .map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(rec).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub fn drive_mount_member(
    pool_id: String,
    disk_id: String,
    letter: String,
) -> Result<Value, String> {
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let rec = drive::mount_member(&pool, &disk_id, &letter).map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(rec).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub fn drive_unmount(letter: String) -> Result<Value, String> {
    drive::unmount(&letter).map_err(|e| e.to_string())?;
    Ok(json!({ "unmounted": letter }))
}

// ------------------------------------------------------------------ sources

fn source_store() -> SourceStore {
    SourceStore::new()
}

#[tauri::command]
pub fn source_list() -> Result<Value, String> {
    let mut list = source_store().list();
    // Pools are always browsable, even before the user adds them manually.
    for p in pool_store().list() {
        let id = format!("pool-{}", p.id);
        if !list.iter().any(|s| s.id == id) {
            list.push(Source::pool(&id, &p.name, &p.id));
        }
    }
    Ok(json!(list))
}

#[tauri::command]
pub fn source_add(name: String, path: String) -> Result<Value, String> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err(format!("{path} does not exist"));
    }
    let s = Source::local(name, p);
    source_store().upsert(&s).map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(s).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub fn source_remove(source_id: String) -> Result<Value, String> {
    source_store().remove(&source_id).map_err(|e| e.to_string())?;
    Ok(json!({ "removed": source_id }))
}

/// Discover local drives and cloud remotes and add them as sources.
#[tauri::command]
pub fn source_discover() -> Result<Value, String> {
    let store = source_store();
    let mut found = sources::discover_local_drives();
    found.extend(sources::discover_rclone_remotes());
    for s in &found {
        store.upsert(s).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "discovered": found.len() }))
}

fn resolve_source(source_id: &str) -> Result<(Source, Option<Pool>), String> {
    let mut list = source_store().list();
    for p in pool_store().list() {
        let id = format!("pool-{}", p.id);
        if !list.iter().any(|s| s.id == id) {
            list.push(Source::pool(&id, &p.name, &p.id));
        }
    }
    let src = list
        .into_iter()
        .find(|s| s.id == source_id)
        .ok_or_else(|| format!("source '{source_id}' not found"))?;
    let pool = src
        .pool_id
        .as_ref()
        .and_then(|pid| pool_store().get(pid));
    Ok((src, pool))
}

// ----------------------------------------------------------------- explorer

#[tauri::command]
pub fn explorer_list(source_id: String, path: Option<String>) -> Result<Value, String> {
    let (src, pool) = resolve_source(&source_id)?;
    let entries = explorer::list(&src, pool.as_ref(), path.unwrap_or_default().as_str())
        .map_err(|e| e.to_string())?;
    Ok(json!(entries))
}

#[tauri::command]
pub fn explorer_mkdir(source_id: String, path: Option<String>, name: String) -> Result<Value, String> {
    let (src, pool) = resolve_source(&source_id)?;
    explorer::mkdir(&src, pool.as_ref(), path.unwrap_or_default().as_str(), &name)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "created": name }))
}

#[tauri::command]
pub fn explorer_delete(source_id: String, path: String) -> Result<Value, String> {
    let (src, pool) = resolve_source(&source_id)?;
    explorer::delete(&src, pool.as_ref(), &path).map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": path }))
}

#[tauri::command]
pub fn explorer_rename(source_id: String, from: String, to: String) -> Result<Value, String> {
    let (src, pool) = resolve_source(&source_id)?;
    explorer::rename(&src, pool.as_ref(), &from, &to).map_err(|e| e.to_string())?;
    Ok(json!({ "renamed": to }))
}

/// Copy / move between two sources (dual pane transfer).
#[tauri::command]
pub fn explorer_copy(
    src_source_id: String,
    src_path: String,
    dst_source_id: String,
    dst_path: String,
    move_files: Option<bool>,
) -> Result<Value, String> {
    let (src, src_pool) = resolve_source(&src_source_id)?;
    let (dst, dst_pool) = resolve_source(&dst_source_id)?;
    let report = explorer::copy(
        &src,
        src_pool.as_ref(),
        &src_path,
        &dst,
        dst_pool.as_ref(),
        &dst_path,
    )
    .map_err(|e| e.to_string())?;
    if move_files.unwrap_or(false) {
        let _ = explorer::delete(&src, src_pool.as_ref(), &src_path);
    }
    Ok(serde_json::to_value(report).map_err(|e| e.to_string())?)
}

// ------------------------------------------------------------------ cluster

fn cluster_store() -> ClusterStore {
    ClusterStore::new()
}

fn cluster_dto(cfg: &ClusterConfig) -> Value {
    let total: u64 = cfg
        .members
        .iter()
        .map(|m| match m.kind {
            SourceKind::Local => fsutil::space(Path::new(&m.target))
                .map(|(t, _)| t)
                .unwrap_or(0),
            _ => 0,
        })
        .sum();
    json!({
        "id": cfg.id,
        "name": cfg.name,
        "redundancy": cfg.redundancy,
        "members": cfg.members,
        "capacity_bytes": total,
    })
}

#[tauri::command]
pub fn cluster_list() -> Result<Value, String> {
    Ok(json!(cluster_store().list().iter().map(cluster_dto).collect::<Vec<_>>()))
}

#[tauri::command]
pub fn cluster_create(name: String, redundancy: Option<usize>) -> Result<Value, String> {
    let limits = license::limits_for(effective_license().tier);
    if let Some(max) = limits.max_clusters {
        let current = cluster_store().list().len();
        if current >= max {
            return Err(format!(
                "your tier allows {max} cluster(s) — upgrade to add more"
            ));
        }
    }
    let mut cfg = ClusterConfig::new(name);
    cfg.redundancy = redundancy.unwrap_or(1).clamp(1, 3);
    cluster_store().save(&cfg).map_err(|e| e.to_string())?;
    Ok(cluster_dto(&cfg))
}

#[tauri::command]
pub fn cluster_add_member(
    cluster_id: String,
    label: String,
    target: String,
    kind: Option<String>,
) -> Result<Value, String> {
    let mut cfg = cluster_store()
        .get(&cluster_id)
        .ok_or_else(|| format!("cluster '{cluster_id}' not found"))?;
    let kind = match kind.as_deref() {
        Some("remote") | Some("Remote") => SourceKind::Remote,
        _ => SourceKind::Local,
    };
    if kind == SourceKind::Local && !Path::new(&target).exists() {
        return Err(format!("{target} does not exist"));
    }
    cfg.members.push(ClusterMember {
        id: format!("m{}", cfg.members.len() + 1),
        label,
        target,
        kind,
    });
    cluster_store().save(&cfg).map_err(|e| e.to_string())?;
    Ok(cluster_dto(&cfg))
}

#[tauri::command]
pub fn cluster_remove_member(cluster_id: String, member_id: String) -> Result<Value, String> {
    let mut cfg = cluster_store()
        .get(&cluster_id)
        .ok_or_else(|| format!("cluster '{cluster_id}' not found"))?;
    cfg.members.retain(|m| m.id != member_id);
    cluster_store().save(&cfg).map_err(|e| e.to_string())?;
    Ok(cluster_dto(&cfg))
}

#[tauri::command]
pub fn cluster_delete(cluster_id: String) -> Result<Value, String> {
    cluster_store().delete(&cluster_id).map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": cluster_id }))
}

// ------------------------------------------------------------------ scanner

#[tauri::command]
pub fn scanner_disks() -> Result<Value, String> {
    let mut rows = Vec::new();
    for s in sources::discover_local_drives() {
        let path = Path::new(&s.target);
        let (total, free) = fsutil::space_or_zero(path);
        let smart = if scanner::smartctl_available() {
            scanner::read_smart(&s.target)
        } else {
            Default::default()
        };
        rows.push(json!({
            "id": s.id,
            "label": s.name,
            "path": s.target,
            "total_bytes": total,
            "free_bytes": free,
            "used_bytes": total.saturating_sub(free),
            "smart": smart,
        }));
    }
    Ok(json!(rows))
}

/// Start a surface scan in the background; poll with `scanner_progress`.
#[tauri::command]
pub fn scanner_surface_start(
    state: tauri::State<'_, std::sync::Arc<AppState>>,
    path: String,
    throttle_bytes_per_sec: Option<u64>,
) -> Result<Value, String> {
    let id = format!("scan-{}", now());
    let app_state = state.inner().clone();
    app_state.set(TaskProgress {
        id: id.clone(),
        label: path.clone(),
        total: 0,
        ..Default::default()
    });
    let throttle = throttle_bytes_per_sec.unwrap_or(0);
    let task_id = id.clone();
    std::thread::spawn(move || {
        let root = PathBuf::from(&path);
        let mut progress = |done: usize, total: u64| {
            app_state.update(&id, |t| {
                t.done = done;
                t.total = total as usize;
            });
        };
        match scanner::surface_scan_with(&root, throttle, &mut progress) {
            Ok(rep) => {
                let value = serde_json::to_value(&rep).unwrap_or(Value::Null);
                app_state.update(&id, |t| {
                    t.finished = true;
                    t.result = Some(value);
                    t.done = t.total;
                });
            }
            Err(e) => {
                app_state.update(&id, |t| {
                    t.finished = true;
                    t.error = Some(e.to_string());
                });
            }
        }
    });
    Ok(json!({ "task": task_id }))
}

#[tauri::command]
pub fn scanner_progress(
    state: tauri::State<'_, std::sync::Arc<AppState>>,
    task: String,
) -> Result<Value, String> {
    match state.get(&task) {
        Some(t) => Ok(json!({
            "id": t.id,
            "label": t.label,
            "done": t.done,
            "total": t.total,
            "bytes": t.bytes,
            "finished": t.finished,
            "error": t.error,
            "result": t.result,
            "percent": t.percent(),
        })),
        None => Err(format!("unknown task '{task}'")),
    }
}

/// Synchronous surface scan (used for small folders and by the CLI).
#[tauri::command]
pub fn scanner_surface(path: String, throttle_bytes_per_sec: Option<u64>) -> Result<Value, String> {
    let rep = scanner::surface_scan(Path::new(&path), throttle_bytes_per_sec.unwrap_or(0))
        .map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(rep).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub fn scanner_evacuate(pool_id: String, disk_id: String) -> Result<Value, String> {
    let mut pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let moved = scanner::evacuate(&mut pool, &disk_id).map_err(|e| e.to_string())?;
    pool_store().save_pool(&pool).map_err(|e| e.to_string())?;
    Ok(json!({ "moved": moved }))
}

// ----------------------------------------------------------------- analyzer

#[tauri::command]
pub fn analyzer_run(target: String, kind: Option<String>, with_hash: Option<bool>) -> Result<Value, String> {
    let hash = with_hash.unwrap_or(true);
    let kind = kind.unwrap_or_else(|| "local".into());
    let analysis = match kind.as_str() {
        "pool" => {
            let pool = pool_store()
                .get(&target)
                .ok_or_else(|| format!("pool '{target}' not found"))?;
            Analysis::from_pool(&pool, hash).map_err(|e| e.to_string())?
        }
        "remote" => {
            let provider = omnidrive_core::cloud::RcloneProvider::new(&target);
            Analysis::from_provider(&provider).map_err(|e| e.to_string())?
        }
        _ => Analysis::from_local(Path::new(&target), hash).map_err(|e| e.to_string())?,
    };
    let duplicates: Vec<Value> = analysis
        .duplicates()
        .iter()
        .map(|g| {
            json!({
                "size": g.first().map(|f| f.size).unwrap_or(0),
                "count": g.len(),
                "files": g.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "total_bytes": analysis.total_bytes,
        "file_count": analysis.files.len(),
        "by_ext": analysis.by_ext,
        "by_category": analysis.by_category,
        "by_month": analysis.by_month,
        "largest": analysis.largest(50).iter().map(|f| json!({"path": f.path, "size": f.size, "ext": f.ext})).collect::<Vec<_>>(),
        "duplicates": duplicates,
        "reclaimable_bytes": analysis.reclaimable_bytes(),
    }))
}

/// Remove duplicate copies that live inside a pool (redundancy aware).
#[tauri::command]
pub fn analyzer_remove_duplicates(pool_id: String) -> Result<Value, String> {
    require(Feature::AnalyzerWrite)?;
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let analysis = Analysis::from_pool(&pool, true).map_err(|e| e.to_string())?;
    let mut removed = 0usize;
    for group in analysis.duplicates() {
        if group.len() < 2 {
            continue;
        }
        // Keep the copies that satisfy the pool duplication level, drop extras.
        let keep = pool.duplication_level();
        let mut to_remove: Vec<String> = Vec::new();
        for (i, f) in group.iter().enumerate() {
            if i >= keep {
                to_remove.push(f.path.clone());
            }
        }
        for path in to_remove {
            if pool.delete_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(json!({ "removed": removed }))
}

/// DrivePool style cleanup: identical content stored under *different* paths.
/// The first path of every group is kept, the others are removed.
#[tauri::command]
pub fn analyzer_remove_duplicate_paths(pool_id: String) -> Result<Value, String> {
    require(Feature::AnalyzerWrite)?;
    let pool = pool_store()
        .get(&pool_id)
        .ok_or_else(|| format!("pool '{pool_id}' not found"))?;
    let analysis = Analysis::from_pool(&pool, true).map_err(|e| e.to_string())?;
    let mut removed = 0usize;
    let mut freed = 0u64;
    for group in analysis.duplicates() {
        if group.len() < 2 {
            continue;
        }
        // group[0] stays, the rest are duplicates living at other paths
        for f in group.iter().skip(1) {
            if pool.delete_file(&f.path).is_ok() {
                removed += 1;
                freed += f.size;
            }
        }
    }
    Ok(json!({ "removed": removed, "freed_bytes": freed }))
}

// --------------------------------------------------------------------- sync

fn job_store() -> JobStore {
    JobStore::new()
}

fn job_dto(cfg: &JobConfig) -> Value {
    json!({
        "name": cfg.job.name,
        "source": cfg.job.source.to_string_lossy(),
        "dest": cfg.job.dest.to_string_lossy(),
        "mode": match cfg.job.mode { SyncMode::Mirror => "Mirror", SyncMode::Bidirectional => "Bidirectional", SyncMode::Backup => "Backup" },
        "conflict": match cfg.job.conflict { ConflictRule::NewestWins => "NewestWins", ConflictRule::SourceWins => "SourceWins", ConflictRule::KeepBoth => "KeepBoth" },
        "schedule_cron": cfg.job.schedule_cron,
        "enabled": cfg.enabled,
        "last_run_unix": cfg.last_run_unix,
        "last_result": cfg.last_result,
    })
}

#[tauri::command]
pub fn sync_list() -> Result<Value, String> {
    Ok(json!(job_store().list().iter().map(job_dto).collect::<Vec<_>>()))
}

#[tauri::command]
pub fn sync_save(job: Value) -> Result<Value, String> {
    let name = job
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or("a job needs a name")?
        .to_string();
    let source = job.get("source").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let dest = job.get("dest").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if source.is_empty() || dest.is_empty() {
        return Err("both a source and a destination are required".into());
    }
    let mode = match job.get("mode").and_then(|v| v.as_str()).unwrap_or("Mirror") {
        "Backup" => SyncMode::Backup,
        "Bidirectional" => SyncMode::Bidirectional,
        _ => SyncMode::Mirror,
    };
    let conflict = match job.get("conflict").and_then(|v| v.as_str()).unwrap_or("NewestWins") {
        "SourceWins" => ConflictRule::SourceWins,
        "KeepBoth" => ConflictRule::KeepBoth,
        _ => ConflictRule::NewestWins,
    };
    let cron = job
        .get("schedule_cron")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());
    if let Some(expr) = &cron {
        omnidrive_core::scheduler::validate_cron(expr)?;
    }
    let enabled = job.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    let cfg = JobConfig {
        job: SyncJob {
            name: name.clone(),
            source: PathBuf::from(source),
            dest: PathBuf::from(dest),
            mode,
            conflict,
            schedule_cron: cron,
        },
        enabled,
        last_run_unix: None,
        last_result: None,
    };
    job_store().save(&cfg).map_err(|e| e.to_string())?;
    Ok(job_dto(&job_store().list().into_iter().find(|c| c.job.name == name).unwrap_or(cfg)))
}

#[tauri::command]
pub fn sync_delete(name: String) -> Result<Value, String> {
    job_store().delete(&name).map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": name }))
}

#[tauri::command]
pub fn sync_run(name: String) -> Result<Value, String> {
    require(Feature::SyncFull)?;
    let entry = job_store().run(&name).map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(entry).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub fn sync_history(n: Option<usize>) -> Result<Value, String> {
    Ok(json!(job_store().history(n.unwrap_or(50))))
}

// ------------------------------------------------------------------ license

#[tauri::command]
pub fn license_status() -> Result<Value, String> {
    let eff = effective_license();
    let f = license::features_for(eff.tier);
    let l = license::limits_for(eff.tier);
    let (_, trial_path) = lic_paths();
    let trial = license::trial_status(&trial_path, now());
    Ok(json!({
        "tier": eff.tier.as_str(),
        "source": eff.source,
        "expiry_unix": eff.expiry_unix,
        "device_limit": eff.device_limit,
        "trial": format!("{trial:?}"),
        "features": {
            "encryption": f.encryption,
            "scheduler": f.scheduler,
            "sync_full": f.sync_full,
            "analyzer_write": f.analyzer_write,
            "hybrid_pool": f.hybrid_pool,
            "remote_control": f.remote_control,
            "logs": f.logs,
            "priority_updates": f.priority_updates,
        },
        "limits": {
            "max_accounts_per_provider": l.max_accounts_per_provider,
            "max_simultaneous_transfers": l.max_simultaneous_transfers,
            "max_pools": l.max_pools,
            "max_clusters": l.max_clusters,
            "max_accounts_per_cluster": l.max_accounts_per_cluster,
            "max_mounts": l.max_mounts,
            "max_devices": l.max_devices,
            "analyzer_read_only": l.analyzer_read_only,
        },
    }))
}

#[tauri::command]
pub fn activate_license(key: String) -> Result<Value, String> {
    let (lp, _) = lic_paths();
    let info = license::verify_key(&key, now()).map_err(|e| e.to_string())?;
    license::save_license(&lp, &key, now()).map_err(|e| e.to_string())?;
    Ok(json!({
        "tier": info.tier.as_str(),
        "expiry_unix": info.expiry_unix,
        "device_limit": info.device_limit,
    }))
}

/// HONEST STUB: the updater plugin is not enabled yet, so this reports the
/// configured endpoint instead of pretending an update was checked.
#[tauri::command]
pub fn check_update() -> Result<Value, String> {
    Ok(json!({
        "status": "not_configured",
        "message": "Auto-update needs the signer keypair and tauri-plugin-updater enabled — see UPDATE.md.",
        "endpoint": "https://github.com/zcus0/omnidrive/releases/latest/download/latest.json",
    }))
}

#[tauri::command]
pub fn list_logs(n: Option<usize>) -> Result<Value, String> {
    let gate = gate();
    let path = store::data_dir().join("omnidrive.log");
    let lines = logging::read_logs_gated(&gate, &path, n.unwrap_or(200))
        .map_err(|e| e.to_string())?;
    Ok(json!(lines))
}

/// Mount kinds re-exported for the UI (kept in one place).
/// Provider + skema field untuk form "Tambah akun cloud".
#[tauri::command]
pub fn rclone_providers() -> Result<Value, String> {
    let list = omnidrive_core::cloud::config::providers().map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(list).map_err(|e| e.to_string())?)
}

/// Simpan remote cloud (tanpa terminal, memakai `rclone config create`).
#[tauri::command]
pub fn rclone_create_remote(
    name: String,
    provider: String,
    params: std::collections::BTreeMap<String, String>,
) -> Result<Value, String> {
    omnidrive_core::cloud::config::create_remote(&name, &provider, &params)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "created": name }))
}

/// Mulai alur OAuth (login lewat browser, token ditangkap otomatis).
#[tauri::command]
pub fn rclone_authorize_start(provider: String) -> Result<Value, String> {
    let task = omnidrive_core::cloud::config::authorize_start(&provider)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "task": task }))
}

#[tauri::command]
pub fn rclone_authorize_status(task: String) -> Result<Value, String> {
    match omnidrive_core::cloud::config::authorize_status(&task) {
        Some(s) => Ok(serde_json::to_value(s).map_err(|e| e.to_string())?),
        None => Err("tugas otorisasi tidak ditemukan".into()),
    }
}

#[tauri::command]
pub fn rclone_authorize_cancel(task: String) -> Result<Value, String> {
    Ok(json!({ "cancelled": omnidrive_core::cloud::config::authorize_cancel(&task) }))
}

/// Buka URL di browser default (untuk halaman login OAuth).
#[tauri::command]
pub fn open_url(url: String) -> Result<Value, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("hanya URL http/https yang boleh dibuka".into());
    }
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("rundll32.exe");
    #[cfg(windows)]
    cmd.arg("url.dll,FileProtocolHandler").arg(&url);
    #[cfg(target_os = "linux")]
    let mut cmd = std::process::Command::new("xdg-open");
    #[cfg(target_os = "linux")]
    cmd.arg(&url);
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(target_os = "macos")]
    cmd.arg(&url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map_err(|e| format!("gagal membuka browser: {e}"))?;
    Ok(json!({ "opened": url }))
}

/// Configured cloud remotes.
#[tauri::command]
pub fn rclone_remotes() -> Result<Value, String> {
    Ok(json!(omnidrive_core::cloud::rclone_remotes()))
}

/// Tool status for the diagnostics page.
#[tauri::command]
pub fn tool_status() -> Result<Value, String> {
    let (rclone_path, rclone_src) = omnidrive_core::tools::describe_rclone();
    let (smart_path, smart_src) = omnidrive_core::tools::describe_smartctl();
    Ok(json!({
        "rclone": {
            "available": rclone_path.is_some(),
            "path": rclone_path.map(|p| p.to_string_lossy().to_string()),
            "source": rclone_src.map(|s| s.label()),
            "config": omnidrive_core::tools::rclone_config_path().to_string_lossy(),
        },
        "smartctl": {
            "available": smart_path.is_some(),
            "path": smart_path.map(|p| p.to_string_lossy().to_string()),
            "source": smart_src.map(|s| s.label()),
        },
    }))
}

#[tauri::command]
pub fn mount_kinds() -> Result<Value, String> {
    Ok(json!({
        "Folder": MountKind::Folder,
        "PoolView": MountKind::PoolView,
        "MemberDisk": MountKind::MemberDisk,
    }))
}
