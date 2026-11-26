//! Tauri v2 shell — thin commands over omnidrive-core.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use omnidrive_core::analyzer::Analysis;
use omnidrive_core::license::{self, FeatureGate};
use omnidrive_core::logging;
use omnidrive_core::pool::LocalPool;
use omnidrive_core::sync::{ConflictRule, SyncEngine, SyncJob, SyncMode};
use std::path::PathBuf;
fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
fn lic_paths() -> (PathBuf, PathBuf) { let d = license::default_data_dir(); (d.join("license.json"), d.join("trial.json")) }
#[tauri::command] fn pool_list(dirs: Vec<String>) -> Result<String, String> { let mut p = LocalPool::new("ui-pool"); for (i, d) in dirs.iter().enumerate() { p.add_disk(format!("disk{i}"), d, 1_000_000_000).map_err(|e| e.to_string())?; } Ok(serde_json::to_string(&p.disks.iter().map(|d| serde_json::json!({"id":d.id,"path":d.path,"free":d.free(),"damaged":d.damaged})).collect::<Vec<_>>()).unwrap()) }
#[tauri::command] fn sync_run(source: String, dest: String) -> Result<String, String> { let r = SyncEngine::run(&SyncJob { name: "ui".into(), source: source.into(), dest: dest.into(), mode: SyncMode::Mirror, conflict: ConflictRule::NewestWins, schedule_cron: None }).map_err(|e| e.to_string())?; Ok(format!("{r:?}")) }
#[tauri::command] fn analyze_path(path: String) -> Result<String, String> { let a = Analysis::from_local(&PathBuf::from(path), true).map_err(|e| e.to_string())?; Ok(serde_json::json!({"files":a.files.len(),"bytes":a.total_bytes,"by_ext":a.by_ext,"duplicates":a.duplicates().len()}).to_string()) }
#[tauri::command] fn license_status() -> Result<serde_json::Value, String> { let (lp, tp) = lic_paths(); let eff = license::resolve_effective(&lp, &tp, now()); let f = license::features_for(eff.tier); let l = license::limits_for(eff.tier);
  Ok(serde_json::json!({"tier": eff.tier.as_str(), "source": eff.source, "expiry_unix": eff.expiry_unix,
    "features": {"encryption":f.encryption,"scheduler":f.scheduler,"sync_full":f.sync_full,"analyzer_write":f.analyzer_write,"hybrid_pool":f.hybrid_pool,"remote_control":f.remote_control,"logs":f.logs,"priority_updates":f.priority_updates},
    "limits": {"max_accounts_per_provider":l.max_accounts_per_provider,"max_simultaneous_transfers":l.max_simultaneous_transfers,"max_pools":l.max_pools,"max_clusters":l.max_clusters,"max_accounts_per_cluster":l.max_accounts_per_cluster,"max_mounts":l.max_mounts,"max_devices":l.max_devices,"analyzer_read_only":l.analyzer_read_only}})) }
#[tauri::command] fn activate_license(key: String) -> Result<String, String> { let (lp, _) = lic_paths(); let info = license::verify_key(&key, now()).map_err(|e| e.to_string())?; license::save_license(&lp, &key, now()).map_err(|e| e.to_string())?; Ok(format!("activated tier={} expiry={} devices={}", info.tier.as_str(), info.expiry_unix, info.device_limit)) }
/// HONEST STUB: returns NotConfigured until the Tauri signer keypair is
/// generated and the placeholder pubkey in tauri.conf.json is replaced,
/// and tauri-plugin-updater is enabled (steps in UPDATE.md). It never
/// pretends an update check happened.
#[tauri::command] fn check_update() -> Result<String, String> { Ok(serde_json::json!({"status":"not_configured","message":"Auto-update endpoint is configured in tauri.conf.json but the signer pubkey is still a PLACEHOLDER. Generate the keypair and enable tauri-plugin-updater per UPDATE.md before release.","endpoint":"https://github.com/zcus0/omnidrive/releases/latest/download/latest.json"}).to_string()) }
#[tauri::command] fn list_logs(n: usize) -> Result<Vec<String>, String> { let (lp, tp) = lic_paths(); let eff = license::resolve_effective(&lp, &tp, now()); let gate = FeatureGate::new(eff.tier); let log = license::default_data_dir().join("omnidrive.log"); logging::read_logs_gated(&gate, &log, n).map_err(|e| e.to_string()) }
fn main() { tauri::Builder::default().invoke_handler(tauri::generate_handler![pool_list, sync_run, analyze_path, license_status, activate_license, check_update, list_logs]).run(tauri::generate_context!()).expect("error while running OmniDrive desktop"); }
