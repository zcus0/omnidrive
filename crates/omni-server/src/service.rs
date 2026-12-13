//! The service layer: every operation the product can perform, in one place,
//! callable from the GUI, the CLI and the local HTTP API.
//!
//! The GUI never touches a backend directly. It sends a [`Command`] to a worker
//! thread and reads the result and the event stream. That keeps one code path
//! per feature and means "script everything the GUI can do" is true by
//! construction.

use crate::dto::*;
use omni_core::events::{Bus, Event};
use omni_core::job::Cancel;
use omni_core::settings::Settings;
use omni_core::{Error, Result};
use omni_vfs::Vfs;
use parking_lot::{Mutex, RwLock};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A backend that is live in this process.
pub struct Mounted {
    pub config: omni_vfs::ProviderConfig,
    pub vfs: Arc<dyn Vfs>,
    pub online: bool,
    pub latency_ms: u64,
    pub error: Option<String>,
    pub checked_at: Instant,
}

/// Running work, so the UI can show and cancel it.
pub struct RunningJob {
    pub id: String,
    pub label: String,
    pub cancel: Arc<Cancel>,
    pub started: Instant,
    pub progress: Arc<Mutex<Option<ProgressDto>>>,
}

/// The whole application state, shared by every front end.
pub struct Service {
    pub bus: Bus,
    pub settings: RwLock<Settings>,
    registry: omni_vfs::Registry,
    backends: RwLock<BTreeMap<String, Arc<Mounted>>>,
    jobs: RwLock<BTreeMap<String, Arc<RunningJob>>>,
    started: Instant,
    op_counter: AtomicU64,
    /// Backends whose name was asked for while offline; resolved lazily.
    pub last_error: RwLock<Option<String>>,
    /// Live filesystem mounts owned by this process.
    pub mounts: omni_mount::MountManager,
}

/// Small helpers the DTO conversions need.
pub trait EntryDtoExt {
    fn from_entry(e: omni_vfs::Entry) -> EntryDto;
}

impl EntryDtoExt for EntryDto {
    fn from_entry(e: omni_vfs::Entry) -> EntryDto {
        EntryDto::from(e)
    }
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Service")
            .field("backends", &self.backends.read().len())
            .field("jobs", &self.jobs.read().len())
            .finish()
    }
}

impl Service {
    /// Build the service and load every configured backend.
    pub fn boot(bus: Bus, settings: Settings) -> Result<Arc<Self>> {
        let svc = Arc::new(Self {
            bus,
            settings: RwLock::new(settings),
            registry: crate::registry::build(),
            backends: RwLock::new(BTreeMap::new()),
            jobs: RwLock::new(BTreeMap::new()),
            started: Instant::now(),
            op_counter: AtomicU64::new(0),
            last_error: RwLock::new(None),
            mounts: omni_mount::MountManager::new(),
        });
        svc.load_configured_backends();
        Ok(svc)
    }

    /// Read provider configs from disk and bring each one up.
    pub fn load_configured_backends(&self) {
        let configs = crate::config::load_providers();
        for cfg in configs {
            let creds = crate::config::load_credentials(&cfg.id).unwrap_or_default();
            let cache = self.settings.read().cache_dir.join("providers").join(&cfg.id);
            let build = omni_vfs::Build {
                config: cfg.clone(),
                creds,
                cache_dir: cache,
            };
            match self.registry.build(&build) {
                Ok(vfs) => {
                    self.backends.write().insert(
                        cfg.id.clone(),
                        Arc::new(Mounted {
                            config: cfg,
                            vfs,
                            online: true,
                            latency_ms: 0,
                            error: None,
                            checked_at: Instant::now(),
                        }),
                    );
                }
                Err(e) => {
                    // Keep it visible but offline, with the reason.
                    let _ = e;
                    self.bus.emit(Event::Log {
                        level: "warn".into(),
                        target: "service".into(),
                        message: format!("backend {} failed to start: {e}", cfg.name),
                    });
                }
            }
        }
    }

    pub fn registry(&self) -> &omni_vfs::Registry {
        &self.registry
    }

    pub fn backend(&self, id: &str) -> Result<Arc<dyn Vfs>> {
        self.backends
            .read()
            .get(id)
            .map(|m| m.vfs.clone())
            .ok_or_else(|| Error::NotFound(format!("backend '{id}'")))
    }

    pub fn backend_name(&self, id: &str) -> String {
        self.backends
            .read()
            .get(id)
            .map(|m| m.config.name.clone())
            .unwrap_or_else(|| id.to_string())
    }

    pub fn backend_ids(&self) -> Vec<String> {
        self.backends.read().keys().cloned().collect()
    }

    pub fn backend_count(&self) -> usize {
        self.backends.read().len()
    }

    pub fn settings_snapshot(&self) -> Settings {
        self.settings.read().clone()
    }

    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    /// Register work so it appears in the UI and can be cancelled.
    pub fn spawn_job<F>(
        self: &Arc<Self>,
        label: impl Into<String>,
        cancel: Arc<Cancel>,
        body: F,
    )
    where
        F: FnOnce(Arc<Service>, Cancel) + Send + 'static,
    {
        let n = self.op_counter.fetch_add(1, Ordering::Relaxed);
        let id = format!("job-{n}");
        let label = label.into();
        let progress = Arc::new(Mutex::new(None));
        let job = Arc::new(RunningJob {
            id: id.clone(),
            label: label.clone(),
            cancel: cancel.clone(),
            started: Instant::now(),
            progress: progress.clone(),
        });
        self.jobs.write().insert(id.clone(), job);
        self.bus.emit(Event::Progress {
            job: id.clone(),
            label: label.clone(),
            done: 0,
            total: 0,
            bytes_done: 0,
            bytes_total: 0,
            rate_bps: 0,
            eta_secs: None,
        });
        let svc = self.clone();
        std::thread::spawn(move || {
            body(svc.clone(), cancel.as_ref().clone());
            svc.jobs.write().remove(&id);
        });
    }

    pub fn running_jobs(&self) -> Vec<String> {
        self.jobs
            .read()
            .values()
            .map(|j| j.label.clone())
            .collect()
    }

    pub fn cancel_job(&self, id: &str) -> bool {
        if let Some(j) = self.jobs.read().get(id) {
            j.cancel.cancel("cancelled by user");
            true
        } else {
            false
        }
    }

    pub fn cancel_all(&self) -> usize {
        let jobs = self.jobs.read();
        for j in jobs.values() {
            j.cancel.cancel("cancelled by user");
        }
        jobs.len()
    }

    pub fn job_progress(&self, id: &str) -> Option<ProgressDto> {
        self.jobs.read().get(id).and_then(|j| *j.progress.lock())
    }

    // ---------------------------------------------------------------- backends

    pub fn list_backends(&self) -> Vec<BackendDto> {
        self.backends
            .read()
            .values()
            .map(|m| BackendDto {
                id: m.config.id.clone(),
                name: m.config.name.clone(),
                kind: m.config.kind,
                enabled: m.config.enabled,
                online: m.online,
                latency_ms: m.latency_ms,
                space: m.vfs.space().ok().flatten().map(crate::space_dto),
                error: m.error.clone(),
                caps: crate::caps_dto(m.vfs.caps()),
                read_only: m.config.read_only,
            })
            .collect()
    }

    /// Probe one backend and record the outcome.
    pub fn probe(&self, id: &str) -> Result<Duration> {
        let vfs = self.backend(id)?;
        let t = Instant::now();
        let r = vfs.ping();
        let dt = t.elapsed();
        let mut map = self.backends.write();
        if let Some(existing) = map.get(id) {
            // Mounted values are shared; replace rather than mutate so no other
            // thread ever sees a half-updated entry.
            let updated = Arc::new(Mounted {
                config: existing.config.clone(),
                vfs: existing.vfs.clone(),
                online: r.is_ok(),
                latency_ms: dt.as_millis() as u64,
                error: r.as_ref().err().map(|e| e.to_string()),
                checked_at: Instant::now(),
            });
            map.insert(id.to_string(), updated);
        }
        r.map(|_| dt)
    }

    pub fn add_backend(
        &self,
        config: omni_vfs::ProviderConfig,
        creds: omni_vfs::Credentials,
    ) -> Result<()> {
        let cache = self.settings.read().cache_dir.join("providers").join(&config.id);
        let build = omni_vfs::Build {
            config: config.clone(),
            creds: creds.clone(),
            cache_dir: cache,
        };
        // Build before persisting, so a wrong config never lands on disk.
        let vfs = self.registry.build(&build)?;
        crate::config::save_provider(&config)?;
        crate::config::save_credentials(&config.id, &creds)?;
        self.backends.write().insert(
            config.id.clone(),
            Arc::new(Mounted {
                config,
                vfs,
                online: true,
                latency_ms: 0,
                error: None,
                checked_at: Instant::now(),
            }),
        );
        Ok(())
    }

    pub fn remove_backend(&self, id: &str) -> Result<()> {
        crate::config::delete_provider(id)?;
        self.backends.write().remove(id);
        Ok(())
    }

    // ---------------------------------------------------------------- listings

    pub fn list(&self, backend: &str, path: &str) -> Result<ListingDto> {
        let vfs = self.backend(backend)?;
        let path = omni_core::hash::normalize_path(path)?;
        let mut entries = vfs.list(&path)?;
        entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        });
        let size = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
        Ok(ListingDto {
            backend: backend.to_string(),
            path,
            entries: entries.into_iter().map(EntryDto::from).collect(),
            size,
            truncated: false,
        })
    }

    /// Search one backend by name glob, depth-limited so a huge tree is safe.
    pub fn search(&self, query: &str, max_results: usize) -> Result<Vec<SearchHitDto>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = if q.contains('*') || q.contains('?') {
            q.to_string()
        } else {
            format!("*{q}*")
        };
        let mut hits = Vec::new();
        let backends = self.backends.read().clone();
        for (id, m) in backends {
            if !m.online {
                continue;
            }
            let mut stack = vec![String::new()];
            let mut visited = 0usize;
            while let Some(dir) = stack.pop() {
                if hits.len() >= max_results || visited > 20_000 {
                    break;
                }
                let Ok(entries) = m.vfs.list(&dir) else { continue };
                for e in entries {
                    visited += 1;
                    if e.is_dir {
                        stack.push(e.path.clone());
                    }
                    if omni_core::glob::match_segment(&pattern, &e.name) {
                        hits.push(SearchHitDto {
                            backend: id.clone(),
                            backend_name: m.config.name.clone(),
                            path: e.path.clone(),
                            is_dir: e.is_dir,
                            size: e.size,
                            modified: e.modified,
                            highlight: highlight(&e.path, q),
                        });
                        if hits.len() >= max_results {
                            break;
                        }
                    }
                }
            }
        }
        hits.sort_by_key(|h| std::cmp::Reverse(h.modified));
        Ok(hits)
    }
}

/// Wrap the matched part of a path in `[[ ]]` so the UI can emphasise it.
pub fn highlight(path: &str, needle: &str) -> String {
    if needle.is_empty() {
        return path.to_string();
    }
    let lower = path.to_lowercase();
    let n = needle.to_lowercase();
    match lower.find(&n) {
        Some(i) => {
            let end = i + n.len();
            format!("{}[[{}]]{}", &path[..i], &path[i..end], &path[end..])
        }
        None => path.to_string(),
    }
}

/// Load a directory into a `ListingDto` without a Service (used by tests).
pub fn list_dir(vfs: &dyn Vfs, path: &str) -> Result<ListingDto> {
    let path = omni_core::hash::normalize_path(path)?;
    let mut entries = vfs.list(&path)?;
    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });
    let size = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
    Ok(ListingDto {
        backend: vfs.id().to_string(),
        path,
        entries: entries.into_iter().map(EntryDto::from).collect(),
        size,
        truncated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_marks_the_match() {
        assert_eq!(highlight("a/movie.mkv", "movie"), "a/[[movie]].mkv");
        assert_eq!(highlight("a/Movie.mkv", "movie"), "a/[[Movie]].mkv");
        assert_eq!(highlight("a/b.txt", "zzz"), "a/b.txt");
        assert_eq!(highlight("a/b.txt", ""), "a/b.txt");
    }
}
