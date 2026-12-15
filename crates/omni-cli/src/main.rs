//! `omni` — script everything the GUI can do.
//!
//! Hand-rolled argument parsing: one small file instead of a dependency, and
//! `--help` is written per command so it stays accurate.

use omni_core::events::Bus;
use omni_core::settings::Settings;
use omni_server::service::Service;
use omni_server::service_ext::NewJob;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return ExitCode::from(2);
    }

    // Global flags are pulled out before the command is parsed.
    let mut rest: Vec<String> = Vec::new();
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--data-dir" => {
                i += 1;
                match args.get(i) {
                    Some(d) => std::env::set_var(omni_core::paths::DATA_ENV, d),
                    None => {
                        eprintln!("--data-dir needs a path");
                        return ExitCode::from(2);
                    }
                }
            }
            "-h" | "--help" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other => rest.push(other.to_string()),
        }
        i += 1;
    }
    if rest.is_empty() {
        print_help();
        return ExitCode::from(2);
    }

    let bus = Bus::new();
    let settings = Settings::load();
    omni_core::logging::init(bus.clone(), &settings.log_level);
    if let Err(e) = omni_core::paths::ensure_dirs() {
        eprintln!("omni: cannot create the data directory: {e}");
        return ExitCode::from(1);
    }
    let svc = match Service::boot(bus, settings) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("omni: {e}");
            return ExitCode::from(1);
        }
    };

    match run(&svc, &rest, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("omni: {e}");
            ExitCode::from(1)
        }
    }
}

type R = Result<(), Box<dyn std::error::Error>>;

/// Split `backend:path` into its two halves.
fn endpoint(s: &str) -> Result<(String, String), String> {
    match s.split_once(':') {
        Some((b, p)) if !b.is_empty() => Ok((b.to_string(), p.to_string())),
        _ => Err(format!("'{s}' should be <backend>:<path>")),
    }
}

fn run(svc: &std::sync::Arc<Service>, args: &[String], json: bool) -> R {
    match args[0].as_str() {
        "info" => {
            let i = svc.info();
            if json {
                println!("{}", serde_json::to_string_pretty(&i)?);
                return Ok(());
            }
            kv("version", &i.version);
            kv("system", &format!("{} {}", i.os, i.arch));
            kv("data", &i.data_dir);
            kv("cache", &i.cache_dir);
            kv("mounting", if i.fuse_available { "available" } else { "unavailable" });
            kv("smart", if i.smartctl_available { "available" } else { "unavailable" });
            kv("backends", &svc.backend_count().to_string());
        }

        "backends" => {
            let list = svc.list_backends();
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(());
            }
            if list.is_empty() {
                println!("no backends yet — add one in the app");
                return Ok(());
            }
            let mut t = Table::new(&["ID", "NAME", "KIND", "STATUS", "USED", "TOTAL"]);
            for b in &list {
                t.row(&[
                    b.id.clone(),
                    b.name.clone(),
                    b.kind.label().to_string(),
                    if b.online {
                        format!("online {}ms", b.latency_ms)
                    } else {
                        "offline".to_string()
                    },
                    b.space.map(|s| omni_core::fmt::bytes(s.used)).unwrap_or_else(|| "—".into()),
                    b.space.map(|s| omni_core::fmt::bytes(s.total)).unwrap_or_else(|| "—".into()),
                ]);
            }
            t.print();
        }

        "ls" => {
            let backend = args.get(1).ok_or("ls needs a backend id")?;
            let path = args.get(2).map(|s| s.as_str()).unwrap_or("");
            let listing = svc.list(backend, path)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&listing)?);
                return Ok(());
            }
            let mut t = Table::new(&["TYPE", "SIZE", "MODIFIED", "NAME"]);
            for e in &listing.entries {
                t.row(&[
                    if e.is_dir { "dir".into() } else { "file".into() },
                    if e.is_dir { "—".into() } else { omni_core::fmt::bytes(e.size) },
                    omni_core::fmt::when(e.modified, omni_core::paths::now_unix()),
                    e.name.clone(),
                ]);
            }
            t.print();
            println!();
            println!(
                "{} item(s), {}",
                listing.entries.len(),
                omni_core::fmt::bytes(listing.size)
            );
        }

        "cp" => {
            let (sb, sp) = endpoint(args.get(1).ok_or("cp needs <backend>:<path>")?)?;
            let (db, dp) = endpoint(args.get(2).ok_or("cp needs a destination")?)?;
            let src = svc.backend(&sb)?;
            let dst = svc.backend(&db)?;
            let settings = svc.settings_snapshot();
            let opts = omni_vfs::transfer::CopyOptions {
                verify: settings.verify_after_copy,
                rate_limit_bps: settings.bandwidth_limit_bytes(),
                ..Default::default()
            };
            let cancel = omni_core::job::Cancel::new();
            let report = omni_vfs::transfer::copy_tree(
                src.as_ref(),
                &sp,
                dst.as_ref(),
                &dp,
                &opts,
                &cancel,
                &mut |stats, bytes, total| {
                    eprint!(
                        "\r{} copied, {} ({}%)",
                        stats.files_copied,
                        omni_core::fmt::bytes(bytes),
                        (bytes * 100).checked_div(total).unwrap_or(0)
                    );
                },
            )?;
            eprintln!();
            println!("{}", report.summary());
            if !report.errors.is_empty() {
                for (p, e) in report.errors.iter().take(20) {
                    eprintln!("  {p}: {e}");
                }
                return Err(format!("{} file(s) failed", report.errors.len()).into());
            }
        }

        "rm" => {
            let (b, p) = endpoint(args.get(1).ok_or("rm needs <backend>:<path>")?)?;
            let vfs = svc.backend(&b)?;
            vfs.delete(&p)?;
            println!("removed {b}:{p}");
        }

        "mkdir" => {
            let (b, p) = endpoint(args.get(1).ok_or("mkdir needs <backend>:<path>")?)?;
            svc.backend(&b)?.create_dir(&p)?;
            println!("created {b}:{p}");
        }

        "mv" => {
            let (b, from) = endpoint(args.get(1).ok_or("mv needs <backend>:<from>")?)?;
            let target = args.get(2).ok_or("mv needs a destination path")?;
            // Accept either `<backend>:<to>` or a bare path on the same backend.
            let to = match target.split_once(':') {
                Some((tb, tp)) if tb == b => tp.to_string(),
                _ => target.clone(),
            };
            svc.backend(&b)?.rename(&from, &to)?;
            println!("moved {from} to {to} on {b}");
        }

        "search" => {
            let q = args.get(1).ok_or("search needs a query")?;
            let hits = svc.search(q, 200)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
                return Ok(());
            }
            if hits.is_empty() {
                println!("no matches");
                return Ok(());
            }
            let mut t = Table::new(&["BACKEND", "SIZE", "MODIFIED", "PATH"]);
            for h in &hits {
                t.row(&[
                    h.backend_name.clone(),
                    if h.is_dir { "—".into() } else { omni_core::fmt::bytes(h.size) },
                    omni_core::fmt::when(h.modified, omni_core::paths::now_unix()),
                    h.highlight.replace("[[", "").replace("]]", ""),
                ]);
            }
            t.print();
        }

        "pools" => {
            let pools = svc.list_pools();
            if json {
                println!("{}", serde_json::to_string_pretty(&pools)?);
                return Ok(());
            }
            if pools.is_empty() {
                println!("no pools yet");
                return Ok(());
            }
            let mut t = Table::new(&["ID", "NAME", "DISKS", "COPIES", "USED", "DEGRADED"]);
            for p in &pools {
                t.row(&[
                    p.id.clone(),
                    p.name.clone(),
                    p.stats.total_disks.to_string(),
                    format!("x{}", p.duplication),
                    omni_core::fmt::bytes(p.stats.stored_bytes),
                    p.stats.degraded_files.to_string(),
                ]);
            }
            t.print();
        }

        "pool" => {
            let what = args.get(1).ok_or("pool needs a command: verify|repair|duplicate|balance")?;
            let id = args.get(2).ok_or("pool needs a pool id")?;
            let msg = match what.as_str() {
                "verify" => svc.pool_verify(id)?,
                "repair" => svc.pool_repair(id)?,
                "duplicate" | "replicate" => svc.pool_duplicate(id)?,
                "balance" => svc.pool_balance_apply(id)?,
                "plan" => {
                    let plan = svc.pool_balance_plan(id)?;
                    if plan.is_empty() {
                        "already balanced".to_string()
                    } else {
                        plan.iter()
                            .map(|(w, b)| format!("{w} ({})", omni_core::fmt::bytes(*b)))
                            .collect::<Vec<_>>()
                            .join("\n")
                    }
                }
                other => return Err(format!("unknown pool command '{other}'").into()),
            };
            println!("{msg}");
        }

        "clusters" => {
            let list = svc.list_clusters();
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(());
            }
            if list.is_empty() {
                println!("no clusters yet");
                return Ok(());
            }
            let mut t = Table::new(&["ID", "NAME", "MEMBERS", "COPIES", "FREE", "TOTAL"]);
            for c in &list {
                t.row(&[
                    c.id.clone(),
                    c.name.clone(),
                    c.members.len().to_string(),
                    format!("x{}", c.redundancy),
                    omni_core::fmt::bytes(c.free),
                    omni_core::fmt::bytes(c.total),
                ]);
            }
            t.print();
        }

        "cluster" => {
            let what = args.get(1).ok_or("cluster needs a command: rebalance")?;
            let id = args.get(2).ok_or("cluster needs an id")?;
            match what.as_str() {
                "rebalance" => println!("{}", svc.cluster_rebalance(id)?),
                other => return Err(format!("unknown cluster command '{other}'").into()),
            }
        }

        "mounts" => {
            let list = svc.list_mounts();
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(());
            }
            let mut t = Table::new(&["ID", "MOUNTPOINT", "REMOTE", "MODE", "MOUNTED"]);
            for m in &list {
                t.row(&[
                    m.id.clone(),
                    m.mountpoint.clone(),
                    format!("{}:{}", m.backend_name, m.remote_path),
                    if m.read_only { "ro".into() } else { "rw".into() },
                    if m.mounted { "yes".into() } else { "no".into() },
                ]);
            }
            t.print();
        }

        "mount" => {
            let (b, p) = endpoint(args.get(1).ok_or("mount needs <backend>:<path>")?)?;
            let mp = args.get(2).ok_or("mount needs a mount point")?;
            let ro = args.iter().any(|a| a == "--ro" || a == "--read-only");
            let id = svc.mount(&b, &p, mp, ro, false)?;
            println!("mounted at {mp} (id {id})");
        }

        "umount" | "unmount" => {
            let id = args.get(1).ok_or("umount needs a mount id")?;
            svc.unmount(id)?;
            println!("unmounted {id}");
        }

        "analyze" => {
            let b = args.get(1).ok_or("analyze needs a backend id")?;
            let path = args.get(2).map(|s| s.as_str()).unwrap_or("");
            let (a, _tree) = svc.analyze(b, path)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&a)?);
                return Ok(());
            }
            kv("files", &a.file_count.to_string());
            kv("total", &omni_core::fmt::bytes(a.total_bytes));
            kv("duplicate waste", &omni_core::fmt::bytes(a.duplicates.reclaimable));
            println!();
            println!("By type:");
            let mut t = Table::new(&["TYPE", "SIZE", "FILES", "SHARE"]);
            for c in &a.by_category {
                t.row(&[
                    c.label.clone(),
                    omni_core::fmt::bytes(c.bytes),
                    c.files.to_string(),
                    format!("{:.1}%", c.share * 100.0),
                ]);
            }
            t.print();
        }

        "jobs" => {
            let list = svc.list_jobs();
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(());
            }
            let mut t = Table::new(&["ID", "NAME", "MODE", "SCHEDULE", "LAST", "STATUS"]);
            for j in &list {
                t.row(&[
                    j.id.clone(),
                    j.name.clone(),
                    j.mode.clone(),
                    if j.schedule.is_empty() { "on demand".into() } else { j.schedule.clone() },
                    omni_core::fmt::when(j.last_run, omni_core::paths::now_unix()),
                    if j.running {
                        "running".into()
                    } else if j.last_ok {
                        "ok".into()
                    } else {
                        "—".into()
                    },
                ]);
            }
            t.print();
        }

        "run" => {
            let id = args.get(1).ok_or("run needs a job id")?;
            let dry = args.iter().any(|a| a == "--dry-run");
            svc.run_job(id, dry)?;
            println!("{} started", if dry { "dry run" } else { "job" });
        }

        "new-job" => {
            let name = args.get(1).ok_or("new-job needs a name")?;
            let (sb, sp) = endpoint(args.get(2).ok_or("new-job needs <backend>:<path> as the source")?)?;
            let (db, dp) = endpoint(args.get(3).ok_or("new-job needs a destination")?)?;
            let mode = args.get(4).map(|s| s.as_str()).unwrap_or("copy");
            let id = svc.create_job(NewJob {
                name: name.clone(),
                src_backend: sb,
                src_path: sp,
                dst_backend: db,
                dst_path: dp,
                mode: mode.to_string(),
                conflict: "newest".into(),
                schedule: String::new(),
            })?;
            println!("created job {id}");
        }

        "health" => {
            let disks = svc.disk_health();
            if json {
                println!("{}", serde_json::to_string_pretty(&disks)?);
                return Ok(());
            }
            if disks.is_empty() {
                println!("no disks found");
                return Ok(());
            }
            let mut t = Table::new(&["DEVICE", "MODEL", "VERDICT", "TEMP", "HOURS", "DETAIL"]);
            for d in &disks {
                t.row(&[
                    d.device.clone(),
                    omni_core::fmt::middle_truncate(&d.model, 24),
                    d.verdict.clone(),
                    d.temperature_c.map(|t| format!("{t} °C")).unwrap_or_else(|| "—".into()),
                    d.power_on_hours.map(|h| h.to_string()).unwrap_or_else(|| "—".into()),
                    omni_core::fmt::middle_truncate(&d.detail, 44),
                ]);
            }
            t.print();
        }

        "dashboard" => {
            let d = svc.dashboard()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&d)?);
                return Ok(());
            }
            kv("backends", &format!("{}/{} online", d.backends_online, d.backends_total));
            kv("capacity", &omni_core::fmt::bytes(d.total_bytes));
            kv("used", &omni_core::fmt::bytes(d.used_bytes));
            kv("free", &omni_core::fmt::bytes(d.free_bytes));
            kv("pools", &d.pool_count.to_string());
            kv("clusters", &d.cluster_count.to_string());
            kv("mounts", &d.mount_count.to_string());
            kv("degraded files", &d.degraded_files.to_string());
            kv("duplicate waste", &omni_core::fmt::bytes(d.dup_reclaimable));
            for a in &d.alerts {
                println!("  [{}] {} — {}", a.tone, a.title, a.detail);
            }
        }

        "watch" => {
            loop {
                print!("\x1b[2J\x1b[H");
                let d = svc.dashboard()?;
                println!(
                    "OmniDrive {}  —  {}/{} backends online",
                    omni_core::VERSION, d.backends_online, d.backends_total
                );
                println!("  capacity {}   used {}   free {}",
                    omni_core::fmt::bytes(d.total_bytes),
                    omni_core::fmt::bytes(d.used_bytes),
                    omni_core::fmt::bytes(d.free_bytes));
                println!("  pools {}   clusters {}   mounts {}   degraded {}",
                    d.pool_count, d.cluster_count, d.mount_count, d.degraded_files);
                for a in &d.alerts {
                    println!("  [{}] {}", a.tone, a.title);
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }

        "update" => {
            match omni_update::check_repo(omni_core::VERSION, omni_update::DEFAULT_REPO) {
                omni_update::Check::UpToDate { current } => {
                    println!("up to date — {current} is the latest release");
                }
                omni_update::Check::Unreachable(e) => {
                    return Err(format!("could not reach the release feed: {e}").into());
                }
                omni_update::Check::UpdateAvailable { current, latest, asset } => {
                    println!("update available: {current} → {latest}");
                    let Some(asset) = asset else {
                        return Err(format!("release {latest} has no build for this machine").into());
                    };
                    if args.iter().any(|a| a == "--check") {
                        println!("  asset: {} ({})", asset.name, omni_core::fmt::bytes(asset.size));
                        return Ok(());
                    }
                    let exe = omni_update::current_exe()?;
                    let stage = omni_update::staging_dir();
                    let archive = stage.join(&asset.name);
                    println!("downloading {}…", asset.name);
                    omni_update::download(&asset, &archive, |done, total| {
                        if total > 0 {
                            eprint!(
                                "\r  {} / {} ({:.0}%)",
                                omni_core::fmt::bytes(done),
                                omni_core::fmt::bytes(total),
                                done as f64 * 100.0 / total as f64
                            );
                        }
                    })?;
                    eprintln!();
                    println!("unpacking…");
                    let extracted = omni_update::extract(&archive, &stage)?;
                    println!("replacing {exe:?}…");
                    omni_update::apply(&extracted, &exe)?;
                    println!("updated to {latest} — run the program again");
                }
            }
        }

        "deps" => {
            let report = omni_server::deps::report();
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            for line in &report.lines {
                println!("{:8} {:24} {}", line.state, line.name, line.detail);
            }
            if report.missing() {
                println!();
                println!("install the missing pieces:");
                for c in &report.commands {
                    println!("  {c}");
                }
            }
        }

        other => {
            eprintln!("omni: unknown command '{other}'\n");
            print_help();
            return Err("unknown command".into());
        }
    }
    Ok(())
}

fn kv(k: &str, v: &str) {
    println!("{:<14} {v}", format!("{k}:"));
}

/// A minimal fixed-width table. Column widths come from the content.
struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    fn new(headers: &[&str]) -> Self {
        Self {
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: Vec::new(),
        }
    }

    fn row(&mut self, cells: &[String]) {
        self.rows.push(cells.to_vec());
    }

    fn print(&self) {
        let cols = self.headers.len();
        let mut w = vec![0usize; cols];
        for (i, h) in self.headers.iter().enumerate() {
            w[i] = h.chars().count();
        }
        for r in &self.rows {
            for (i, c) in r.iter().enumerate().take(cols) {
                w[i] = w[i].max(c.chars().count());
            }
        }
        let line = |cells: &[String]| {
            cells
                .iter()
                .enumerate()
                .take(cols)
                .map(|(i, c)| format!("{c:<width$}", width = w[i]))
                .collect::<Vec<_>>()
                .join("  ")
        };
        println!("{}", line(&self.headers));
        println!(
            "{}",
            w.iter().map(|n| "-".repeat(*n)).collect::<Vec<_>>().join("  ")
        );
        for r in &self.rows {
            println!("{}", line(r));
        }
    }
}

fn print_help() {
    println!(
        "omni {version} — drive everything from a terminal

USAGE
  omni <command> [arguments] [--json] [--data-dir <path>]

COMMANDS
  info                        Version, folders, capabilities
  backends                    Every configured backend
  dashboard                   One screen of totals and alerts
  watch                       Redraw the dashboard every 2 s

  ls <backend> [path]         List a folder
  search <query>              Find files by name across all backends
  cp <backend>:<path> <backend>:<path>   Copy a tree, verified
  rm <backend>:<path>         Delete
  mkdir <backend>:<path>      Create a folder
  mv <backend>:<from> <to>    Rename

  pools                       List drive pools
  pool verify|repair|duplicate|balance|plan <id>
  clusters                    List cloud clusters
  cluster rebalance <id>

  mounts                      List mounts
  mount <backend>:<path> <mountpoint> [--ro]
  umount <id>

  analyze <backend> [path]    Usage breakdown, metadata only
  jobs                        List sync jobs
  new-job <name> <backend>:<path> <backend>:<path> [mode]
  run <id> [--dry-run]

  health                      Disk health from SMART

MODES for new-job: copy (default), mirror, sync, incremental, backup

FLAGS
  --json        Machine-readable output on every read command
  --data-dir    Override the state directory (same as OMNIDRIVE_DATA_DIR)

Examples
  omni ls gdrive photos/2024
  omni cp gdrive:photos onedrive:backup/photos
  omni pool plan media
  omni mount gdrive:movies ~/mnt/movies --ro
  omni analyze onedrive --json | jq .by_category",
        version = omni_core::VERSION
    );
}
