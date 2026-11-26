//! omnidrive CLI — manual std arg parsing (no clap: build must not depend on extra crates).
use omnidrive_core::analyzer::Analysis;
use omnidrive_core::cloud::LocalProvider;
use omnidrive_core::cluster::ClusterPool;
use omnidrive_core::pool::{LocalPool, StorageVolume};
use omnidrive_core::scanner;
use omnidrive_core::sync::{ConflictRule, SyncEngine, SyncJob, SyncMode};
use std::path::PathBuf;
use omnidrive_core::license::{self, Tier};
use omnidrive_core::{logging, scheduler};
fn now_unix() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
fn data_dir() -> PathBuf { license::default_data_dir() }
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let run = || -> Result<(), Box<dyn std::error::Error>> {
        match a.first().map(|s| s.as_str()) {
            Some("analyze") => { let path = a.get(1).ok_or("usage: omnidrive analyze <path>")?; let an = Analysis::from_local(&PathBuf::from(path), true)?; println!("files={} bytes={} by_ext={:?}", an.files.len(), an.total_bytes, an.by_ext); println!("largest: {:?}", an.largest(5).iter().map(|f| (&f.path, f.size)).collect::<Vec<_>>()); println!("duplicate groups: {}", an.duplicates().len()); }
            Some("sync") => { // omnidrive sync run <src> <dst> [mirror|backup|bidirectional]
                let src = a.get(2).ok_or("usage: omnidrive sync run <src> <dst> [mode]")?; let dst = a.get(3).ok_or("missing dst")?;
                let mode = match a.get(4).map(|s| s.as_str()) { Some("backup") => SyncMode::Backup, Some("bidirectional") => SyncMode::Bidirectional, _ => SyncMode::Mirror };
                let rep = SyncEngine::run(&SyncJob { name: "cli".into(), source: src.into(), dest: dst.into(), mode, conflict: ConflictRule::NewestWins, schedule_cron: None })?; println!("{rep:?}"); }
            Some("pool") => { // omnidrive pool list|add <dir...>
                let mut p = LocalPool::new("cli-pool"); for (i, d) in a.iter().skip(2).enumerate() { p.add_disk(format!("disk{i}"), d, 1_000_000_000)?; } println!("pool '{}': {} disks, total={} free={}", p.volume_name(), p.disks.len(), p.total_space(), p.free_space()); for d in &p.disks { println!("  {} {} free={} damaged={}", d.id, d.path.display(), d.free(), d.damaged); } }
            Some("scan") => { let path = a.get(1).ok_or("usage: omnidrive scan <path> [device]")?; let rep = scanner::surface_scan(&PathBuf::from(path), 0)?; println!("surface: {rep:?}"); if let Some(dev) = a.get(2) { println!("smart({dev}): {:?}", scanner::read_smart(dev)); } }
            Some("cluster") => { // omnidrive cluster info <dir1> <dir2> ...
                let mut c = ClusterPool::new("cli-cluster", std::env::temp_dir().join("omni-cluster-map.json")); for (i, d) in a.iter().skip(2).enumerate() { c.add(Box::new(LocalProvider::new(format!("p{i}"), d, 1_000_000_000))); } let (t, f, n) = c.info(); println!("cluster providers={n} total={t} free={f}"); }
            Some("license") => {
                let dir = data_dir(); let lp = dir.join("license.json"); let tp = dir.join("trial.json"); let now = now_unix();
                match a.get(1).map(|s| s.as_str()) {
                    Some("activate") => { let key = a.get(2).ok_or("usage: omnidrive license activate <key>")?; let info = license::verify_key(key, now).map_err(|e| e.to_string())?; license::save_license(&lp, key, now)?; println!("activated: tier={} expiry={} devices={}", info.tier.as_str(), info.expiry_unix, info.device_limit); }
                    Some("trial-start") => { let st = license::trial_start(&tp, now)?; println!("trial started: first_run={} machine={} status={:?}", st.first_run_unix, st.machine_id, license::trial_status(&tp, now)); }
                    Some("gen-key") => { // ISSUER/DEV ONLY tool
                        let tier = Tier::parse(a.get(2).map(|s| s.as_str()).unwrap_or("PREMIUM"))?; let days: u64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(365);
                        let dev_lim = license::limits_for(tier).max_devices.unwrap_or(99); let exp = if days==0 {0} else {now + days*86400};
                        println!("{}", license::issue_key(tier, exp, dev_lim)); }
                    _ => { let eff = license::resolve_effective(&lp, &tp, now); let f = license::features_for(eff.tier); let l = license::limits_for(eff.tier);
                        println!("tier={} source={} expiry={} device_limit={}", eff.tier.as_str(), eff.source, eff.expiry_unix, eff.device_limit);
                        println!("features: encryption={} scheduler={} hybrid={} remote={} logs={} priority_updates={}", f.encryption, f.scheduler, f.hybrid_pool, f.remote_control, f.logs, f.priority_updates);
                        println!("limits: accounts_per_provider={:?} transfers={:?} pools={:?} clusters={:?} cluster_accounts={:?} mounts={:?} devices={:?} analyzer_read_only={}", l.max_accounts_per_provider, l.max_simultaneous_transfers, l.max_pools, l.max_clusters, l.max_accounts_per_cluster, l.max_mounts, l.max_devices, l.analyzer_read_only);
                        println!("trial: {:?}", license::trial_status(&tp, now)); }
                } }
            Some("daemon") => {
                let jobs_path = a.iter().find_map(|s| s.strip_prefix("--jobs=").map(PathBuf::from)).unwrap_or_else(|| data_dir().join("jobs.json"));
                if a.iter().any(|s| s=="--once") { let rep = scheduler::run_once(&jobs_path, now_unix())?; println!("daemon --once: checked={} due={} ran={} results={:?}", rep.checked, rep.due, rep.ran, rep.results); }
                else { println!("daemon: tick 30s, jobs={} (Ctrl-C to stop)", jobs_path.display()); scheduler::run_daemon(&jobs_path, Some(&data_dir().join("omnidrive.log")))?; } }
            Some("mount") => {
                let dir = data_dir(); let be = omnidrive_core::mount::RcloneMountBackend::new(dir.join("mounts.json"), dir.join("mount-cache"));
                match a.get(1).map(|s| s.as_str()) {
                    Some("list") => { println!("rclone_available={}", be.rclone_available()); for m in be.list_mounts() { println!("  {} -> {} pid={}", m.remote, m.mount_point, m.pid); } }
                    Some("add") => { let remote = a.get(2).ok_or("usage: omnidrive mount add <remote> <mount_point>")?; let point = a.get(3).ok_or("missing mount_point")?; let eff = license::resolve_effective(&dir.join("license.json"), &dir.join("trial.json"), now_unix()); be.check_mount_allowed(&license::FeatureGate::new(eff.tier))?; let rec = be.mount_remote(remote, point)?; println!("mounted {} -> {} pid={}", rec.remote, rec.mount_point, rec.pid); }
                    Some("remove") => { let point = a.get(2).ok_or("usage: omnidrive mount remove <mount_point>")?; be.unmount(point)?; println!("unmounted {point}"); }
                    _ => println!("usage: omnidrive mount list|add <remote> <point>|remove <point>"), } }
            Some("logs") => { let dir = data_dir(); let eff = license::resolve_effective(&dir.join("license.json"), &dir.join("trial.json"), now_unix()); let gate = license::FeatureGate::new(eff.tier); let n: usize = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(50); match logging::read_logs_gated(&gate, &dir.join("omnidrive.log"), n) { Ok(lines) => for l in lines { println!("{l}"); }, Err(e) => println!("logs unavailable: {e} (full logs are Dev tier only)") } }
            _ => { println!("Zcus OmniDrive v0.2\nusage:\n  omnidrive analyze <path>\n  omnidrive sync run <src> <dst> [mirror|backup|bidirectional]\n  omnidrive pool list|add <dir...>\n  omnidrive scan <path> [/dev/device]\n  omnidrive cluster info <dir1> [dir2...]\n  omnidrive license status|activate <key>|trial-start|gen-key <tier> <days>\n  omnidrive daemon [--once] [--jobs=<path>]\n  omnidrive mount list|add|remove\n  omnidrive logs [n]  (Dev tier)"); }
        } Ok(()) };
    if let Err(e) = run() { eprintln!("error: {e}"); std::process::exit(1); }
}
