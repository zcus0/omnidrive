//! The rest of the service: pools, clusters, mounts, analysis, jobs, disks.
//!
//! Split from `service.rs` only to keep each file a readable size; it is the
//! same `impl Service`.

use crate::dto::*;
use crate::service::Service;
use omni_core::events::Event;
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_pool::pool::PoolStore;
use std::sync::Arc;

/// A job request from the caller, before it has an id.
#[derive(Debug, Clone)]
pub struct NewJob {
    pub name: String,
    pub src_backend: String,
    pub src_path: String,
    pub dst_backend: String,
    pub dst_path: String,
    pub mode: String,
    pub conflict: String,
    pub schedule: String,
}

impl Service {
    // ------------------------------------------------------------- pools

    pub fn pool_store(&self) -> PoolStore {
        PoolStore::default_path()
    }

    pub fn list_pools(&self) -> Vec<PoolDto> {
        let store = self.pool_store();
        store
            .list()
            .into_iter()
            .map(|mut p| {
                p.refresh_offline_flags();
                let idx = omni_pool::index::FileIndex::ensure_current(&p).unwrap_or_default();
                let stats = idx.stats(&p);
                let disks = p
                    .disks
                    .iter()
                    .map(|d| PoolDiskDto {
                        id: d.id.clone(),
                        label: d.label.clone(),
                        path: d.path.to_string_lossy().to_string(),
                        role: d.role.label().to_string(),
                        capacity: d.total_space(),
                        free: d.free_space(),
                        used: d.used(),
                        used_pct: if d.total_space() > 0 {
                            (d.used() as f64 / d.total_space() as f64 * 100.0) as f32
                        } else {
                            0.0
                        },
                        pool_bytes: d.pool_bytes(),
                        online: d.is_online(),
                        damaged: d.damaged,
                        read_only: d.read_only,
                        quota_pct: d.quota_pct,
                        quota_bytes: d.quota_bytes,
                        over_quota: d.over_quota(),
                    })
                    .collect();
                PoolDto {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    duplication: p.duplication,
                    disks,
                    stats: PoolStatsDto {
                        file_count: stats.file_count,
                        unique_bytes: stats.unique_bytes,
                        stored_bytes: stats.stored_bytes,
                        capacity: stats.capacity,
                        free: stats.free,
                        degraded_files: stats.degraded_files,
                        healthy_disks: stats.healthy_disks,
                        total_disks: stats.total_disks,
                        pending_bytes: stats.pending_bytes,
                    },
                    rules: p
                        .rules
                        .placement
                        .iter()
                        .map(|r| RuleDto {
                            pattern: r.pattern.clone(),
                            kind: "placement".into(),
                            detail: r.describe(),
                            duplication: r.duplication,
                        })
                        .chain(p.rules.folder_rules.iter().map(|f| RuleDto {
                            pattern: f.prefix.clone(),
                            kind: "folder".into(),
                            detail: format!("x{} copies", f.duplication),
                            duplication: Some(f.duplication),
                        }))
                        .collect(),
                    mount_letter: None,
                }
            })
            .collect()
    }

    pub fn create_pool(&self, name: &str, disks: &[String], duplication: u8) -> Result<String> {
        if name.trim().is_empty() {
            return Err(Error::Invalid("a pool needs a name".into()));
        }
        if disks.is_empty() {
            return Err(Error::Invalid("a pool needs at least one member folder".into()));
        }
        let mut pool = omni_pool::Pool::new(name.trim());
        pool.duplication = duplication.clamp(1, 3);
        for d in disks {
            let path = std::path::Path::new(d);
            crate::config::check_writable_dir(path)?;
            pool.add_disk(
                &path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| d.clone()),
                path,
            )?;
        }
        // A folder may appear only once, and two members on one filesystem give
        // no redundancy at all — warn about that in the id, but allow it.
        pool.index = Some(omni_pool::index::FileIndex::scan(&pool).unwrap_or_default());
        for d in &pool.disks {
            omni_pool::prepare_member(&d.path, &pool)?;
        }
        self.pool_store().save(&pool)?;
        Ok(pool.id)
    }

    pub fn delete_pool(&self, id: &str) -> Result<()> {
        self.pool_store().delete(id)
    }

    fn with_pool<R>(&self, id: &str, f: impl FnOnce(&mut omni_pool::Pool) -> R) -> Result<R> {
        let store = self.pool_store();
        let mut pool = store
            .get(id)
            .ok_or_else(|| Error::NotFound(format!("pool '{id}'")))?;
        let out = f(&mut pool);
        store.save(&pool)?;
        Ok(out)
    }

    pub fn pool_add_disk(&self, pool: &str, path: &str) -> Result<()> {
        crate::config::check_writable_dir(std::path::Path::new(path))?;
        self.with_pool(pool, |p| {
            let label = std::path::Path::new(path)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.to_string());
            p.add_disk(&label, path)
        })??;
        Ok(())
    }

    pub fn pool_remove_disk(&self, pool: &str, disk: &str) -> Result<()> {
        let out = self.with_pool(pool, |p| {
            let cancel = Cancel::new();
            omni_pool::evacuate::remove_member(p, disk, &cancel)
        })?;
        match out {
            Ok(report) => {
                if !report.still_degraded.is_empty() {
                    return Err(Error::Other(format!(
                        "{} file(s) are still only on this disk; free space elsewhere first",
                        report.still_degraded.len()
                    )));
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    pub fn pool_set_duplication(&self, pool: &str, duplication: u8) -> Result<()> {
        self.with_pool(pool, |p| p.duplication = duplication.clamp(1, 3))
    }

    pub fn pool_set_quota(&self, pool: &str, disk: &str, pct: u8, bytes: u64) -> Result<()> {
        self.with_pool(pool, |p| {
            if let Some(d) = p.disk_mut(disk) {
                d.quota_pct = pct.min(100);
                d.quota_bytes = bytes;
            }
        })
    }

    pub fn pool_verify(&self, pool: &str) -> Result<String> {
        let out = self.with_pool(pool, |p| {
            let cancel = Cancel::new();
            omni_pool::heal::repair(p, &cancel)
        })??;
        Ok(out.summary())
    }

    pub fn pool_repair(&self, pool: &str) -> Result<String> {
        let out = self.with_pool(pool, |p| {
            let cancel = Cancel::new();
            omni_pool::heal::repair(p, &cancel)
        })??;
        Ok(out.summary())
    }

    pub fn pool_duplicate(&self, pool: &str) -> Result<String> {
        let out = self.with_pool(pool, |p| {
            let cancel = Cancel::new();
            omni_pool::duplicate::replicate(p, &cancel)
        })??;
        Ok(out.summary())
    }

    /// What a balance pass would move, without moving anything.
    pub fn pool_balance_plan(&self, pool: &str) -> Result<Vec<(String, u64)>> {
        let plan = self.with_pool(pool, |p| omni_pool::balance::plan_fresh(p))??;
        Ok(plan
            .moves
            .into_iter()
            .map(|m| (format!("{} → {}", m.from, m.to), m.size))
            .collect())
    }

    pub fn pool_balance_apply(&self, pool: &str) -> Result<String> {
        let out = self.with_pool(pool, |p| {
            let cancel = Cancel::new();
            omni_pool::balance::apply(p, &cancel)
        })??;
        Ok(out.summary())
    }

    pub fn pool_evacuate(&self, pool: &str, disk: &str) -> Result<String> {
        let out = self.with_pool(pool, |p| {
            let cancel = Cancel::new();
            omni_pool::evacuate::evacuate(p, disk, &cancel)
        })??;
        Ok(out.summary())
    }

    /// Read a file out of a pool, so the Explorer can preview it.
    pub fn pool_read(&self, pool: &str, path: &str) -> Result<Vec<u8>> {
        let p = self
            .pool_store()
            .get(pool)
            .ok_or_else(|| Error::NotFound(format!("pool '{pool}'")))?;
        omni_pool::volume::read(&p, path)
    }

    // ------------------------------------------------------------- clusters

    fn cluster_config_path() -> std::path::PathBuf {
        omni_core::paths::sub("clusters.json")
    }

    fn cluster_configs(&self) -> Vec<omni_cluster::cluster::Cluster> {
        omni_core::store::read_or_default(&Self::cluster_config_path())
    }

    fn save_cluster(&self, c: &omni_cluster::cluster::Cluster) -> Result<()> {
        let mut all = self.cluster_configs();
        match all.iter_mut().position(|x| x.id == c.id) {
            Some(i) => all[i] = c.clone(),
            None => all.push(c.clone()),
        }
        omni_core::store::write_json(&Self::cluster_config_path(), &all)
    }

    fn build_cluster(&self, cfg: &omni_cluster::cluster::Cluster) -> Result<omni_cluster::ClusterVolume> {
        let mut backends = std::collections::BTreeMap::new();
        for m in &cfg.members {
            if let Ok(v) = self.backend(&m.backend) {
                backends.insert(m.backend.clone(), v);
            }
        }
        Ok(omni_cluster::ClusterVolume::new(cfg.clone(), backends))
    }

    pub fn list_clusters(&self) -> Vec<ClusterDto> {
        self.cluster_configs()
            .into_iter()
            .map(|c| {
                let vol = self.build_cluster(&c);
                let (total, free) = vol.as_ref().map(|v| v.capacity()).unwrap_or((0, 0));
                let (files, degraded) = vol
                    .as_ref()
                    .map(|v| {
                        let m = v.manifest();
                        (m.len() as u64, v.degraded().len() as u64)
                    })
                    .unwrap_or((0, 0));
                ClusterDto {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    redundancy: c.redundancy,
                    members: c
                        .members
                        .iter()
                        .map(|m| {
                            let v = self.backend(&m.backend).ok();
                            let space = v.as_ref().and_then(|v| v.space().ok().flatten());
                            ClusterMemberDto {
                                id: m.id.clone(),
                                backend: m.backend.clone(),
                                prefix: m.prefix.clone(),
                                weight: m.weight,
                                priority: m.priority,
                                total: space.map(|s| s.total).unwrap_or(0),
                                free: space.map(|s| s.free).unwrap_or(0),
                                online: v.is_some(),
                                read_only: m.read_only,
                            }
                        })
                        .collect(),
                    total,
                    free,
                    file_count: files,
                    degraded_files: degraded,
                    encrypted: c.encrypted(),
                }
            })
            .collect()
    }

    pub fn create_cluster(&self, name: &str, backends: &[String], redundancy: u8) -> Result<String> {
        if name.trim().is_empty() {
            return Err(Error::Invalid("a cluster needs a name".into()));
        }
        if backends.is_empty() {
            return Err(Error::Invalid("pick at least one backend".into()));
        }
        let mut c = omni_cluster::cluster::Cluster::new(name.trim());
        c.redundancy = redundancy.clamp(1, 3);
        for (i, b) in backends.iter().enumerate() {
            self.backend(b)?;
            c.members.push(omni_cluster::cluster::ClusterMember::new(
                format!("m{i}"),
                b.clone(),
                self.backend_name(b),
            ));
        }
        self.save_cluster(&c)?;
        Ok(c.id)
    }

    pub fn delete_cluster(&self, id: &str) -> Result<()> {
        let mut all = self.cluster_configs();
        all.retain(|c| c.id != id);
        omni_core::store::write_json(&Self::cluster_config_path(), &all)?;
        omni_cluster::manifest::ManifestStore::for_cluster(id).delete()
    }

    pub fn cluster_rebalance(&self, id: &str) -> Result<String> {
        let cfg = self
            .cluster_configs()
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| Error::NotFound(format!("cluster '{id}'")))?;
        let vol = self.build_cluster(&cfg)?;
        let report = omni_cluster::recover::recover(&vol, &Cancel::new())?;
        Ok(report.summary())
    }

    // ------------------------------------------------------------- mounts

    pub fn mount_manager(&self) -> &omni_mount::MountManager {
        &self.mounts
    }

    pub fn list_mounts(&self) -> Vec<MountDto> {
        let mgr = self.mount_manager();
        mgr.records()
            .into_iter()
            .map(|r| MountDto {
                id: r.id.clone(),
                backend: r.backend.clone(),
                backend_name: r.backend_name.clone(),
                remote_path: r.remote_path.clone(),
                mountpoint: r.mountpoint.to_string_lossy().to_string(),
                read_only: r.read_only,
                mounted: mgr.is_mounted(&r.id),
                cache_bytes: r.cache_bytes,
                started: r.created_unix,
                persist: r.persist,
                error: None,
            })
            .collect()
    }

    pub fn mount(
        &self,
        backend: &str,
        path: &str,
        mountpoint: &str,
        read_only: bool,
        persist: bool,
    ) -> Result<String> {
        let vfs = self.backend(backend)?;
        let settings = self.settings_snapshot();
        let record = omni_mount::MountRecord {
            id: omni_core::paths::unique_id(&format!(
                "{}-{}",
                backend,
                omni_vfs::leaf(mountpoint)
            )),
            backend: backend.to_string(),
            backend_name: self.backend_name(backend),
            remote_path: path.to_string(),
            mountpoint: std::path::PathBuf::from(mountpoint),
            read_only,
            cache_bytes: settings.mount_vfs_cache_bytes,
            persist,
            created_unix: omni_core::paths::now_unix(),
            kind: None,
        };
        let id = self
            .mount_manager()
            .mount(record, vfs, settings.mount_allow_other)?;
        self.bus.emit(Event::Mount {
            target: backend.to_string(),
            mountpoint: mountpoint.to_string(),
            mounted: true,
            error: None,
        });
        Ok(id)
    }

    pub fn unmount(&self, id: &str) -> Result<()> {
        self.mount_manager().unmount(id)
    }

    // ------------------------------------------------------------- analysis

    pub fn analyze(&self, backend: &str, path: &str) -> Result<(AnalysisDto, Vec<TreeNodeDto>)> {
        let vfs = self.backend(backend)?;
        let scanner = omni_analyzer::scan::Scanner::new(vfs.as_ref(), Default::default());
        let a = scanner.scan(path, &Cancel::new())?;

        let dupes = omni_analyzer::duplicate::find(
            vfs.as_ref(),
            path,
            &Default::default(),
            &Cancel::new(),
        )
        .unwrap_or_default();

        // Sunburst needs children by path; the scan already walked it, so reading
        // one level again is cheap by comparison.
        let layout = omni_analyzer::sunburst::build_sunburst(
            if path.is_empty() { backend } else { path },
            a.total_bytes,
            |p| {
                vfs.list(p)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|e| omni_analyzer::sunburst::TreeNode {
                        name: e.name,
                        path: e.path,
                        bytes: e.size,
                        files: if e.is_dir { 0 } else { 1 },
                        is_dir: e.is_dir,
                        ..Default::default()
                    })
                    .collect()
            },
            2,
            0.02,
        );

        let dto = AnalysisDto {
            backend: backend.to_string(),
            root: path.to_string(),
            file_count: a.file_count,
            total_bytes: a.total_bytes,
            by_category: a
                .by_category
                .iter()
                .map(|b| BucketDto {
                    label: b.label.clone(),
                    bytes: b.bytes,
                    files: b.files,
                    share: b.share,
                })
                .collect(),
            by_year: a
                .by_year
                .iter()
                .map(|b| BucketDto {
                    label: b.label.clone(),
                    bytes: b.bytes,
                    files: b.files,
                    share: b.share,
                })
                .collect(),
            largest: a
                .largest
                .iter()
                .map(|f| EntryDto {
                    path: f.path.clone(),
                    name: f.name.clone(),
                    is_dir: false,
                    size: f.size,
                    modified: f.modified,
                    ext: f.name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default(),
                    hash: None,
                    dup_group: None,
                })
                .collect(),
            duplicates: DuplicateDto {
                groups: dupes.groups.len() as u64,
                files: dupes.files,
                reclaimable: dupes.reclaimable,
                sample: dupes
                    .groups
                    .iter()
                    .take(10)
                    .map(|g| DuplicateGroupDto {
                        hash: g.hash.clone(),
                        size: g.size,
                        paths: g.paths.clone(),
                        keep: g.keep,
                    })
                    .collect(),
            },
            scanned_at: omni_core::paths::now_unix(),
            duration_ms: a.duration.as_millis() as u64,
        };
        let tree = layout
            .nodes
            .into_iter()
            .map(|n| TreeNodeDto {
                name: n.name,
                path: n.path,
                bytes: n.bytes,
                files: n.files,
                is_dir: n.is_dir,
                arc_start: n.arc_start,
                arc_len: n.arc_len,
                depth: n.depth,
            })
            .collect();
        Ok((dto, tree))
    }

    pub fn duplicates(&self, backend: &str, path: &str) -> Result<DuplicateDto> {
        let vfs = self.backend(backend)?;
        let d = omni_analyzer::duplicate::find(
            vfs.as_ref(),
            path,
            &Default::default(),
            &Cancel::new(),
        )?;
        Ok(DuplicateDto {
            groups: d.groups.len() as u64,
            files: d.files,
            reclaimable: d.reclaimable,
            sample: d
                .groups
                .iter()
                .take(50)
                .map(|g| DuplicateGroupDto {
                    hash: g.hash.clone(),
                    size: g.size,
                    paths: g.paths.clone(),
                    keep: g.keep,
                })
                .collect(),
        })
    }

    pub fn cleanup(&self, backend: &str, paths: &[String]) -> Result<String> {
        let vfs = self.backend(backend)?;
        let plan = omni_analyzer::cleanup::CleanupPlan {
            delete: paths
                .iter()
                .map(|p| {
                    let size = vfs.stat(p).map(|e| e.size).unwrap_or(0);
                    (p.clone(), size)
                })
                .collect(),
            ..Default::default()
        };
        let r = omni_analyzer::cleanup::apply(vfs.as_ref(), &plan, &Cancel::new())?;
        Ok(r.summary())
    }

    // ------------------------------------------------------------- jobs

    pub fn job_store(&self) -> omni_sync::JobStore {
        omni_sync::JobStore::default_path()
    }

    pub fn list_jobs(&self) -> Vec<JobDto> {
        self.job_store()
            .list()
            .into_iter()
            .map(|j| JobDto {
                id: j.id.clone(),
                name: j.name.clone(),
                src_backend: j.src.backend.clone(),
                src_path: j.src.path.clone(),
                dst_backend: j.dst.backend.clone(),
                dst_path: j.dst.path.clone(),
                mode: j.mode.clone(),
                conflict: j.conflict.clone(),
                schedule: j.schedule.clone(),
                enabled: j.enabled,
                last_run: j.last_run,
                last_ok: j.last_ok,
                last_message: j.last_message.clone(),
                next_run: j.next_run(),
                running: self.running_jobs().iter().any(|id| id == &j.id),
                progress: self.job_progress(&j.id),
            })
            .collect()
    }

    pub fn create_job(&self, j: NewJob) -> Result<String> {
        if j.name.trim().is_empty() {
            return Err(Error::Invalid("a job needs a name".into()));
        }
        self.backend(&j.src_backend)?;
        self.backend(&j.dst_backend)?;
        if !j.schedule.trim().is_empty() {
            omni_sync::schedule::validate(&j.schedule)?;
        }
        let mut job = omni_sync::SyncJob::new(
            j.name.trim(),
            omni_sync::job::Endpoint::new(j.src_backend, j.src_path),
            omni_sync::job::Endpoint::new(j.dst_backend, j.dst_path),
            j.mode,
        );
        job.conflict = j.conflict;
        job.schedule = j.schedule;
        self.job_store().save(&job)?;
        Ok(job.id)
    }

    pub fn delete_job(&self, id: &str) -> Result<()> {
        self.job_store().delete(id)
    }

    /// Run a job on a worker thread. `dry_run` plans and reports without moving.
    pub fn run_job(self: &Arc<Self>, id: &str, dry_run: bool) -> Result<()> {
        let job = self
            .job_store()
            .get(id)
            .ok_or_else(|| Error::NotFound(format!("job '{id}'")))?;
        let src = self.backend(&job.src.backend)?;
        let dst = self.backend(&job.dst.backend)?;
        let svc = self.clone();
        let label = job.name.clone();
        let cancel = Cancel::new();
        let jid = job.id.clone();
        self.spawn_job(label.clone(), cancel.clone(), move |_svc, c| {
            let mut job = job;
            if dry_run {
                let r = omni_sync::engine::dry_run(&job, src.as_ref(), dst.as_ref());
                let (ok, message) = match r {
                    Ok(plan) => (true, plan.summary()),
                    Err(e) => (false, e.to_string()),
                };
                svc.bus.emit(Event::JobDone {
                    job: jid,
                    label,
                    ok,
                    message,
                });
                return;
            }
            match omni_sync::engine::run(&mut job, src.as_ref(), dst.as_ref(), &c) {
                Ok(rec) => {
                    let _ = svc.job_store().save(&job);
                    svc.bus.emit(Event::JobDone {
                        job: jid,
                        label,
                        ok: rec.ok,
                        message: rec.message,
                    });
                }
                Err(e) => svc.bus.emit(Event::JobDone {
                    job: jid,
                    label,
                    ok: false,
                    message: e.to_string(),
                }),
            }
        });
        Ok(())
    }

    // ------------------------------------------------------------- disks

    pub fn disk_health(&self) -> Vec<DiskHealthDto> {
        let mut out = Vec::new();
        for device in omni_scanner::smart::list_devices() {
            let smart = omni_scanner::smart::read_smart(&device);
            let nvme = device.contains("nvme");
            let scan = omni_scanner::surface::ScanState::load(&device).map(|s| s.report);
            let temp = smart.temperature_c;
            let h = omni_scanner::health::DiskHealth::assess(&device, smart, scan, temp, nvme);
            out.push(DiskHealthDto {
                device: h.device.clone(),
                model: h.model.clone(),
                serial: h.serial.clone(),
                verdict: h.verdict.label().to_string(),
                healthy: h.smart.passed,
                temperature_c: h.temperature_c,
                power_on_hours: h.smart.power_on_hours,
                reallocated: h.smart.reallocated,
                pending: h.smart.pending,
                uncorrectable: h.smart.uncorrectable,
                wear_level: h.smart.wear_level,
                detail: h.detail.clone(),
                recommendation: h.recommendation.clone(),
                scan_progress: h.scan.as_ref().map(|s| s.progress()),
                last_scan: h.last_scan,
                memberships: h.memberships.clone(),
            });
        }
        out
    }

    pub fn start_surface_scan(self: &Arc<Self>, disk: &str) -> Result<()> {
        let device = disk.to_string();
        let svc = self.clone();
        let cancel = Cancel::new();
        self.spawn_job(
            format!("Surface scan {device}"),
            cancel.clone(),
            move |_s, c| {
                let path = std::path::PathBuf::from(&device);
                let total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let resume = omni_scanner::surface::ScanState::load(&device);
                let mut scan = omni_scanner::surface::SurfaceScan::new(&device, total, resume);
                let mut last = 0u64;
                let r = scan.run(&path, &c, &mut |rep| {
                    if rep.bytes_scanned > last {
                        last = rep.bytes_scanned;
                        svc.bus.emit(Event::Progress {
                            job: device.clone(),
                            label: format!("Scanning {device}"),
                            done: rep.chunks,
                            total: 0,
                            bytes_done: rep.bytes_scanned,
                            bytes_total: rep.total_bytes,
                            rate_bps: 0,
                            eta_secs: None,
                        });
                    }
                });
                let message = match r {
                    Ok(rep) => rep.summary(),
                    Err(e) => e.to_string(),
                };
                svc.bus.emit(Event::JobDone {
                    job: device.clone(),
                    label: format!("Surface scan {device}"),
                    ok: true,
                    message,
                });
            },
        );
        Ok(())
    }

    pub fn cancel_surface_scan(&self, disk: &str) {
        let label = format!("Surface scan {disk}");
        for id in self.running_jobs() {
            if id == label {
                self.cancel_job(&id);
            }
        }
    }

    // ------------------------------------------------------------- dashboard

    pub fn dashboard(&self) -> Result<DashboardDto> {
        let backends = self.list_backends();
        let mut d = DashboardDto {
            backends_total: backends.len() as u32,
            backends_online: backends.iter().filter(|b| b.online).count() as u32,
            ..Default::default()
        };
        for b in &backends {
            if let Some(s) = b.space {
                d.total_bytes += s.total;
                d.used_bytes += s.used;
                d.free_bytes += s.free;
            }
        }
        let pools = self.list_pools();
        d.pool_count = pools.len() as u32;
        d.degraded_files = pools.iter().map(|p| p.stats.degraded_files).sum();
        let clusters = self.list_clusters();
        d.cluster_count = clusters.len() as u32;
        d.mount_count = self.list_mounts().iter().filter(|m| m.mounted).count() as u32;
        d.job_count = self.list_jobs().len() as u32;

        // The index is optional: without it the dashboard still works.
        if let Ok(db) = omni_index::Db::open(omni_index::Db::default_path()) {
            if let Ok(t) = omni_index::stats::totals(&db) {
                d.file_count = t.files;
            }
            if let Ok(w) = omni_index::stats::duplicate_waste(&db) {
                d.dup_reclaimable = w;
            }
        }

        let disks = self.disk_health();
        d.disks_at_risk = disks
            .iter()
            .filter(|x| x.verdict == "failing" || x.verdict == "watch")
            .count() as u32;
        if d.disks_at_risk > 0 {
            d.alerts.push(AlertDto {
                tone: "err".into(),
                title: format!("{} disk(s) need attention", d.disks_at_risk),
                detail: disks
                    .iter()
                    .filter(|x| x.verdict == "failing")
                    .map(|x| x.device.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
                action: Some("Open".into()),
            });
        }
        if d.degraded_files > 0 {
            d.alerts.push(AlertDto {
                tone: "warn".into(),
                title: format!("{} file(s) have fewer copies than they should", d.degraded_files),
                detail: "A pool member may be offline, or a disk needs repairing".into(),
                action: Some("Open".into()),
            });
        }
        if d.backends_total > 0 && d.backends_online < d.backends_total {
            d.alerts.push(AlertDto {
                tone: "warn".into(),
                title: format!(
                    "{} backend(s) are unreachable",
                    d.backends_total - d.backends_online
                ),
                detail: "Check the network or the credentials".into(),
                action: Some("Open".into()),
            });
        }
        Ok(d)
    }

    pub fn info(&self) -> AppInfoDto {
        AppInfoDto {
            version: omni_core::VERSION.to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            data_dir: omni_core::paths::data_dir().to_string_lossy().to_string(),
            cache_dir: omni_core::paths::cache_dir().to_string_lossy().to_string(),
            config_path: crate::config::config_display_path(),
            fuse_available: omni_mount::availability().available,
            smartctl_available: omni_scanner::smart::smartctl_available(),
            backends: self.registry().kinds(),
            uptime_secs: self.uptime().as_secs(),
        }
    }

    /// Delete a set of paths from one backend.
    pub fn delete_paths(&self, backend: &str, paths: &[String]) -> Result<usize> {
        let vfs = self.backend(backend)?;
        let mut n = 0;
        for p in paths {
            vfs.delete(p)?;
            n += 1;
        }
        Ok(n)
    }

    /// List a pool like a backend, for the Explorer.
    pub fn pool_listing(&self, pool: &str, path: &str) -> Result<ListingDto> {
        let p = self
            .pool_store()
            .get(pool)
            .ok_or_else(|| Error::NotFound(format!("pool '{pool}'")))?;
        let mut entries = Vec::new();
        for e in omni_pool::volume::list(&p, path)? {
            let rel = e.to_string_lossy().replace('\\', "/");
            if let Ok((_, size, is_dir)) = omni_pool::volume::stat(&p, &rel) {
                entries.push(EntryDto {
                    path: rel.clone(),
                    name: omni_vfs::leaf(&rel).to_string(),
                    is_dir,
                    size,
                    modified: 0,
                    ext: rel.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default(),
                    hash: None,
                    dup_group: None,
                });
            }
        }
        let size = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
        Ok(ListingDto {
            backend: pool.to_string(),
            path: path.to_string(),
            entries,
            size,
            truncated: false,
        })
    }
}
