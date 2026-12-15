//! The GUI's own state: what is on screen, what is loading, and the bridge to
//! the service layer. All blocking work is handed to the service; this file
//! never reads a disk or the network on the UI thread.

use crate::app::{Shell, Tab};
use crate::theme::{self, Palette};
use omni_core::events::{Bus, Event};
use omni_core::settings::{Settings, Theme};
use omni_server::dto::*;
use omni_server::service::Service;
use omni_vfs::BackendKind;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Per-page load state, so a page can show a skeleton instead of "0 items".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load {
    Idle,
    Busy,
    Ready,
    Failed,
}

/// One pane of the explorer.
#[derive(Debug, Clone)]
pub struct Pane {
    pub backend: String,
    pub path: String,
    pub listing: ListingDto,
    pub load: Load,
    pub error: Option<String>,
    pub selected: Vec<String>,
    pub history: Vec<(String, String)>,
    pub filter: String,
    pub sort: SortKey,
    pub desc: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Modified,
    Kind,
}

impl Pane {
    pub fn new(backend: String) -> Self {
        Self {
            backend,
            path: String::new(),
            listing: ListingDto::default(),
            load: Load::Idle,
            error: None,
            selected: Vec::new(),
            history: Vec::new(),
            filter: String::new(),
            sort: SortKey::Name,
            desc: false,
        }
    }

    /// Visible entries after the filter and sort are applied.
    pub fn visible(&self) -> Vec<&EntryDto> {
        let mut v: Vec<&EntryDto> = self
            .listing
            .entries
            .iter()
            .filter(|e| {
                self.filter.is_empty()
                    || e.name.to_lowercase().contains(&self.filter.to_lowercase())
            })
            .collect();
        v.sort_by(|a, b| {
            if a.is_dir != b.is_dir {
                return b.is_dir.cmp(&a.is_dir);
            }
            let ord = match self.sort {
                SortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Modified => a.modified.cmp(&b.modified),
                SortKey::Kind => a.ext.to_lowercase().cmp(&b.ext.to_lowercase()),
            };
            if self.desc {
                ord.reverse()
            } else {
                ord
            }
        });
        v
    }

    pub fn selected_size(&self) -> u64 {
        self.listing
            .entries
            .iter()
            .filter(|e| self.selected.contains(&e.path))
            .map(|e| e.size)
            .sum()
    }
}

/// A dialog the user is filling in.
pub enum Dialog {
    None,
    AddBackend(AddBackendState),
    CreatePool(CreatePoolState),
    CreateJob(CreateJobState),
    Mount(MountState),
    CreateCluster(CreateClusterState),
    Confirm(ConfirmState),
    ProviderFields(ProviderFieldsState),
}

pub struct ConfirmState {
    pub title: String,
    pub body: String,
    pub danger: bool,
    pub command: Option<Command>,
}


#[derive(Clone)]
pub struct ProviderFieldsState {
    pub kind: BackendKind,
    pub name: String,
    pub values: BTreeMap<String, String>,
    pub username: String,
    pub password: String,
    pub error: Option<String>,
    /// Which step: 0 = pick a kind, 1 = fill in fields.
    pub step: u8,
}

impl Default for ProviderFieldsState {
    fn default() -> Self {
        Self {
            kind: BackendKind::Local,
            name: String::new(),
            values: BTreeMap::new(),
            username: String::new(),
            password: String::new(),
            error: None,
            step: 0,
        }
    }
}

#[derive(Clone)]
#[derive(Default)]
pub struct AddBackendState {
    pub kind: Option<BackendKind>,
    pub name: String,
    pub values: BTreeMap<String, String>,
    pub username: String,
    pub password: String,
    pub error: Option<String>,
    /// 0 = pick a backend kind, 1 = fill in its fields.
    pub step: u8,
}

#[derive(Default, Clone)]
pub struct CreatePoolState {
    pub name: String,
    pub disks: Vec<String>,
    pub duplication: u8,
    pub browse: Option<String>,
    pub error: Option<String>,
}

#[derive(Default, Clone)]
pub struct CreateClusterState {
    pub name: String,
    pub backends: Vec<String>,
    pub redundancy: u8,
    pub error: Option<String>,
}

#[derive(Default, Clone)]
pub struct CreateJobState {
    pub name: String,
    pub src_backend: String,
    pub src_path: String,
    pub dst_backend: String,
    pub dst_path: String,
    pub mode: String,
    pub conflict: String,
    pub schedule: String,
    pub error: Option<String>,
}

#[derive(Default, Clone)]
pub struct MountState {
    pub backend: String,
    pub path: String,
    pub mountpoint: String,
    pub read_only: bool,
    pub persist: bool,
    pub error: Option<String>,
}

/// The application.
pub struct App {
    pub svc: Arc<Service>,
    /// The event bus, for helpers that emit progress themselves.
    pub bus: omni_core::events::Bus,
    pub shell: Shell,
    pub settings: Settings,
    pub events: crossbeam_channel::Receiver<Event>,
    pub logs: Vec<(String, String, String)>,

    pub backends: Vec<BackendDto>,
    pub dashboard: DashboardDto,
    pub pools: Vec<PoolDto>,
    pub clusters: Vec<ClusterDto>,
    pub mounts: Vec<MountDto>,
    pub jobs: Vec<JobDto>,
    pub disks: Vec<DiskHealthDto>,
    pub analysis: Option<AnalysisDto>,
    pub tree: Vec<TreeNodeDto>,
    pub search_hits: Vec<SearchHitDto>,

    pub pools_load: Load,
    pub clusters_load: Load,
    pub mounts_load: Load,
    pub jobs_load: Load,
    pub disks_load: Load,
    pub dash_load: Load,

    pub left: Pane,
    pub right: Pane,
    pub active_pane: bool,

    pub dialog: Dialog,
    pub pool_selected: Option<String>,
    pub cluster_selected: Option<String>,
    pub analyze_backend: String,
    pub analyze_path: String,
    pub analyze_load: Load,
    pub sunburst_hover: Option<usize>,

    /// A message shown above the page until dismissed.
    pub banner: Option<(String, crate::theme::Tone)>,

    /// Paths waiting for a delete confirmation, and which pane they came from.
    pub pending_delete: Option<(bool, Vec<String>)>,
    /// A command queued by a confirmation dialog.
    pub pending_command: Option<omni_server::dto::Command>,
    /// Filter text for the log view on the Settings page.
    pub log_filter: String,
    /// A disk removal waiting for confirmation: (pool id, disk id).
    pub pending_remove_disk: Option<(String, String)>,
    /// A backend removal waiting for confirmation.
    pub pending_remove_backend: Option<String>,
    /// The mount form's in-progress values.
    pub mount_draft: Option<crate::pages::mounts::MountDraft>,
    /// Duplicate paths waiting for a cleanup confirmation.
    pub pending_duplicate_cleanup: Option<Vec<String>>,
    /// Result of the last update check, if any.
    pub update: Option<omni_update::Check>,
    /// A check or download is running right now.
    pub update_busy: bool,
    /// Download progress as (done, total) bytes.
    pub update_progress: Option<(u64, u64)>,
    /// Set once an update has been applied and the app needs restarting.
    pub update_ready: bool,
    /// Results sent back by the updater worker threads.
    pub update_rx: crossbeam_channel::Receiver<UpdateMsg>,
    pub update_tx: crossbeam_channel::Sender<UpdateMsg>,
}

/// What an updater worker tells the UI.
#[derive(Debug, Clone)]
pub enum UpdateMsg {
    Checked(omni_update::Check),
    Progress(u64, u64),
    Applied(String),
    Failed(String),
}

impl App {
    /// The tab currently shown.
    pub fn tab_now(&self) -> Tab {
        self.shell.tab
    }

    /// Ask GitHub for a newer release, on a worker thread.
    ///
    /// The result arrives on `update_rx` and is drained by [`App::pump_updates`]
    /// — the App is owned by the window loop, so a worker cannot borrow it.
    pub fn check_for_updates(&mut self) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        let tx = self.update_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(UpdateMsg::Checked(omni_update::check(omni_core::VERSION)));
        });
    }

    /// Download and apply an update, then tell the user to restart.
    pub fn start_update(&mut self, asset: omni_update::Asset) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        self.update_progress = Some((0, asset.size));
        let tx = self.update_tx.clone();
        std::thread::spawn(move || {
            let exe = match omni_update::current_exe() {
                Ok(e) => e,
                Err(e) => {
                    let _ = tx.send(UpdateMsg::Failed(e.to_string()));
                    return;
                }
            };
            let stage = omni_update::staging_dir();
            let archive = stage.join(&asset.name);

            let progress_tx = tx.clone();
            let outcome = omni_update::download(&asset, &archive, move |done, total| {
                let _ = progress_tx.send(UpdateMsg::Progress(done, total));
            })
            .and_then(|_| {
                let extracted = omni_update::extract(&archive, &stage)?;
                omni_update::apply(&extracted, &exe)
            });

            match outcome {
                Ok(()) => {
                    let _ = tx.send(UpdateMsg::Applied(asset.name));
                }
                Err(e) => {
                    let _ = tx.send(UpdateMsg::Failed(e.to_string()));
                }
            }
        });
    }

    /// Drain messages the updater workers sent since the last frame.
    pub fn pump_updates(&mut self) {
        while let Ok(msg) = self.update_rx.try_recv() {
            match msg {
                UpdateMsg::Checked(c) => {
                    self.update_busy = false;
                    let had = self.update.is_some();
                    self.update = Some(c.clone());
                    // A first check that finds nothing is not worth a banner.
                    if !had && c.has_update() {
                        if let omni_update::Check::UpdateAvailable { latest, .. } = &c {
                            self.banner = Some((
                                format!("Version {latest} is available — see Settings"),
                                crate::theme::Tone::Info,
                            ));
                        }
                    }
                }
                UpdateMsg::Progress(done, total) => {
                    self.update_progress = Some((done, total));
                }
                UpdateMsg::Applied(name) => {
                    self.update_busy = false;
                    self.update_progress = None;
                    self.update_ready = true;
                    self.banner = Some((
                        format!("{name} installed — restart OmniDrive to finish"),
                        crate::theme::Tone::Ok,
                    ));
                }
                UpdateMsg::Failed(e) => {
                    self.update_busy = false;
                    self.update_progress = None;
                    self.banner = Some((e, crate::theme::Tone::Err));
                }
            }
        }
    }

    /// Run a command that a confirmation dialog queued.
    pub fn run_command(&mut self, cmd: omni_server::dto::Command) {
        use omni_server::dto::Command as C;
        match cmd {
            C::PoolRepair { id } => {
                match self.svc.pool_repair(&id) {
                    Ok(m) => self.banner = Some((m, crate::theme::Tone::Ok)),
                    Err(e) => self.banner = Some((e.to_string(), crate::theme::Tone::Err)),
                }
                self.load_pools();
            }
            C::PoolVerify { id } => {
                match self.svc.pool_verify(&id) {
                    Ok(m) => self.banner = Some((m, crate::theme::Tone::Ok)),
                    Err(e) => self.banner = Some((e.to_string(), crate::theme::Tone::Err)),
                }
                self.load_pools();
            }
            C::CancelAll => {
                let n = self.svc.cancel_all();
                self.banner = Some((format!("{n} job(s) cancelled"), crate::theme::Tone::Info));
            }
            _ => {}
        }
    }
}

impl App {
    pub fn boot() -> Result<Self, String> {
        let bus = Bus::new();
        let settings = Settings::load();
        omni_core::logging::init(bus.clone(), &settings.log_level);
        omni_core::paths::ensure_dirs().map_err(|e| e.to_string())?;
        let events = bus.subscribe();
        let (update_tx, update_rx) = crossbeam_channel::unbounded();
        let svc = Service::boot(bus.clone(), settings.clone()).map_err(|e| e.to_string())?;

        let logs = omni_core::logging::tail(200)
            .into_iter()
            .map(|line| ("info".to_string(), "file".to_string(), line))
            .collect();

        let mut app = Self {
            svc,
            bus,
            shell: Shell::new(Tab::from_key(&settings.last_tab)),
            settings,
            events,
            logs,
            backends: Vec::new(),
            dashboard: DashboardDto::default(),
            pools: Vec::new(),
            clusters: Vec::new(),
            mounts: Vec::new(),
            jobs: Vec::new(),
            disks: Vec::new(),
            analysis: None,
            tree: Vec::new(),
            search_hits: Vec::new(),
            pools_load: Load::Idle,
            clusters_load: Load::Idle,
            mounts_load: Load::Idle,
            jobs_load: Load::Idle,
            disks_load: Load::Idle,
            dash_load: Load::Idle,
            left: Pane::new(String::new()),
            right: Pane::new(String::new()),
            active_pane: false,
            dialog: Dialog::None,
            pool_selected: None,
            cluster_selected: None,
            analyze_backend: String::new(),
            analyze_path: String::new(),
            analyze_load: Load::Idle,
            sunburst_hover: None,
            banner: None,
            pending_delete: None,
            pending_command: None,
            log_filter: String::new(),
            pending_remove_disk: None,
            pending_remove_backend: None,
            mount_draft: None,
            pending_duplicate_cleanup: None,
            update: None,
            update_busy: false,
            update_progress: None,
            update_ready: false,
            update_rx,
            update_tx,
        };
        app.refresh_all();
        // One quiet check in the background; the result shows up as a banner
        // only if there actually is something to install.
        if app.settings.check_updates {
            app.check_for_updates();
        }
        Ok(app)
    }

    pub fn palette(&self) -> Palette {
        let accent = theme::parse_hex(
            &self.settings.accent,
            egui::Color32::from_rgb(0x5b, 0x8c, 0xff),
        );
        let dark = match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => true,
        };
        if dark {
            Palette::dark(accent)
        } else {
            Palette::light(accent)
        }
    }

    pub fn theme_pref(&self) -> egui::ThemePreference {
        match self.settings.theme {
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::Light => egui::ThemePreference::Light,
            Theme::System => egui::ThemePreference::System,
        }
    }

    pub fn toggle_theme(&mut self) {
        self.settings.theme = match self.settings.theme {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::System => Theme::Light,
        };
        self.save_settings();
    }

    pub fn save_settings(&mut self) {
        let _ = self.settings.save();
        *self.svc.settings.write() = self.settings.clone();
    }

    pub fn go(&mut self, tab: Tab) {
        if self.shell.tab != tab {
            self.shell.nav_stack.push(self.shell.tab);
        }
        self.shell.tab = tab;
        self.settings.last_tab = tab.key().to_string();
        self.save_settings();
        self.refresh_tab(tab);
    }

    pub fn open_backend(&mut self, id: &str) {
        self.left = Pane::new(id.to_string());
        self.load_pane(true);
        self.go(Tab::Explorer);
    }

    pub fn back(&mut self) {
        if let Some(t) = self.shell.nav_stack.pop() {
            self.shell.tab = t;
        }
    }

    pub fn busy(&self) -> bool {
        !self.svc.running_jobs().is_empty()
            || self.pools_load == Load::Busy
            || self.mounts_load == Load::Busy
            || self.jobs_load == Load::Busy
            || self.disks_load == Load::Busy
    }

    pub fn running_jobs(&self) -> Vec<String> {
        self.svc.running_jobs()
    }

    pub fn backend_count(&self) -> usize {
        self.backends.len()
    }

    pub fn mount_count(&self) -> usize {
        self.mounts.iter().filter(|m| m.mounted).count()
    }

    pub fn cache_summary(&self) -> String {
        omni_core::fmt::bytes(self.settings.cache_max_bytes)
    }

    /// A short badge for a tab, e.g. a count of degraded files.
    pub fn tab_badge(&self, tab: Tab) -> Option<String> {
        match tab {
            Tab::Pools => {
                let n = self.dashboard.degraded_files;
                (n > 0).then(|| n.to_string())
            }
            Tab::Health => {
                let n = self.dashboard.disks_at_risk;
                (n > 0).then(|| n.to_string())
            }
            Tab::Drives => {
                let n = self.dashboard.backends_total as u64;
                (n > 0).then(|| n.to_string())
            }
            Tab::Sync => {
                let n = self.dashboard.job_count;
                (n > 0).then(|| n.to_string())
            }
            Tab::Mounts => {
                let n = self.dashboard.mount_count;
                (n > 0).then(|| n.to_string())
            }
            _ => None,
        }
    }

    pub fn backend_summaries(&self) -> Vec<(String, String, BackendKind, bool)> {
        self.backends
            .iter()
            .map(|b| (b.id.clone(), b.name.clone(), b.kind, b.online))
            .collect()
    }

    pub fn backend_options(&self) -> Vec<(String, String)> {
        self.backends
            .iter()
            .map(|b| (b.id.clone(), b.name.clone()))
            .collect()
    }

    // ------------------------------------------------------------- data loading

    pub fn refresh_all(&mut self) {
        let svc = self.svc.clone();
        self.backends = svc.list_backends();
        if self.left.backend.is_empty() {
            if let Some(first) = self.backends.first() {
                self.left = Pane::new(first.id.clone());
            }
        }
        if self.right.backend.is_empty() {
            if let Some(second) = self.backends.get(1).or(self.backends.first()) {
                self.right = Pane::new(second.id.clone());
            }
        }
        if self.analyze_backend.is_empty() {
            if let Some(first) = self.backends.first() {
                self.analyze_backend = first.id.clone();
            }
        }
        self.load_pane(true);
        self.load_pane(false);
        self.refresh_tab(self.shell.tab);
    }

    pub fn refresh_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Dashboard => self.load_dashboard(),
            Tab::Pools => self.load_pools(),
            Tab::Cluster => self.load_clusters(),
            Tab::Mounts => self.load_mounts(),
            Tab::Sync => self.load_jobs(),
            Tab::Health => self.load_disks(),
            Tab::Explorer => {
                if self.left.load == Load::Idle {
                    self.load_pane(true);
                }
                if self.right.load == Load::Idle {
                    self.load_pane(false);
                }
            }
            Tab::Analyze
                if self.analysis.is_none() && self.analyze_load == Load::Idle => {
                    self.run_analysis();
                }
            _ => {}
        }
    }

    pub fn load_dashboard(&mut self) {
        self.dash_load = Load::Busy;
        let svc = self.svc.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(svc.dashboard());
        });
        match rx.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(Ok(d)) => {
                self.dashboard = d;
                self.dash_load = Load::Ready;
            }
            Ok(Err(e)) => {
                self.dash_load = Load::Failed;
                self.banner = Some((e.to_string(), crate::theme::Tone::Err));
            }
            Err(_) => {
                self.dash_load = Load::Failed;
                self.banner = Some((
                    "the dashboard is taking too long — a backend may be unreachable".into(),
                    crate::theme::Tone::Warn,
                ));
            }
        }
    }

    pub fn load_pools(&mut self) {
        self.pools_load = Load::Busy;
        self.pools = self.svc.list_pools();
        if self.pool_selected.is_none() {
            self.pool_selected = self.pools.first().map(|p| p.id.clone());
        }
        self.pools_load = Load::Ready;
    }

    pub fn load_clusters(&mut self) {
        self.clusters_load = Load::Busy;
        self.clusters = self.svc.list_clusters();
        if self.cluster_selected.is_none() {
            self.cluster_selected = self.clusters.first().map(|c| c.id.clone());
        }
        self.clusters_load = Load::Ready;
    }

    pub fn load_mounts(&mut self) {
        self.mounts_load = Load::Busy;
        self.mounts = self.svc.list_mounts();
        self.mounts_load = Load::Ready;
    }

    pub fn load_jobs(&mut self) {
        self.jobs_load = Load::Busy;
        self.jobs = self.svc.list_jobs();
        self.jobs_load = Load::Ready;
    }

    pub fn load_disks(&mut self) {
        self.disks_load = Load::Busy;
        self.disks = self.svc.disk_health();
        self.disks_load = Load::Ready;
    }

    /// Load one explorer pane. `left` selects which.
    pub fn load_pane(&mut self, left: bool) {
        let pane = if left { &self.left } else { &self.right };
        if pane.backend.is_empty() {
            return;
        }
        let backend = pane.backend.clone();
        let path = pane.path.clone();
        let svc = self.svc.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(svc.list(&backend, &path));
        });
        let (pane_mut, other) = if left {
            (&mut self.left, &self.right)
        } else {
            (&mut self.right, &self.left)
        };
        pane_mut.load = Load::Busy;
        match rx.recv_timeout(std::time::Duration::from_secs(20)) {
            Ok(Ok(l)) => {
                pane_mut.listing = l;
                pane_mut.load = Load::Ready;
                pane_mut.error = None;
            }
            Ok(Err(e)) => {
                pane_mut.load = Load::Failed;
                pane_mut.error = Some(e.to_string());
                pane_mut.listing = ListingDto::default();
            }
            Err(_) => {
                pane_mut.load = Load::Failed;
                pane_mut.error = Some("timed out reaching the backend".into());
            }
        }
        let _ = other;
    }

    pub fn navigate(&mut self, left: bool, path: String) {
        {
            let pane = if left { &mut self.left } else { &mut self.right };
            pane.history.push((pane.backend.clone(), pane.path.clone()));
            pane.path = path;
            pane.selected.clear();
        }
        self.load_pane(left);
    }

    pub fn pane_up(&mut self, left: bool) {
        let target = {
            let pane = if left { &self.left } else { &self.right };
            if pane.path.is_empty() {
                return;
            }
            omni_vfs::parent(&pane.path).to_string()
        };
        self.navigate(left, target);
    }

    pub fn run_analysis(&mut self) {
        let backend = self.analyze_backend.clone();
        let path = self.analyze_path.clone();
        if backend.is_empty() {
            return;
        }
        self.analyze_load = Load::Busy;
        let svc = self.svc.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(svc.analyze(&backend, &path));
        });
        match rx.recv_timeout(std::time::Duration::from_secs(120)) {
            Ok(Ok(a)) => {
                self.tree = a.1;
                self.analysis = Some(a.0);
                self.analyze_load = Load::Ready;
            }
            Ok(Err(e)) => {
                self.analyze_load = Load::Failed;
                self.banner = Some((e.to_string(), crate::theme::Tone::Err));
            }
            Err(_) => {
                self.analyze_load = Load::Failed;
                self.banner = Some((
                    "the scan is still running — results will appear when it finishes".into(),
                    crate::theme::Tone::Info,
                ));
            }
        }
    }

    pub fn do_search(&mut self) {
        let q = self.shell.search.clone();
        if q.trim().is_empty() {
            self.search_hits.clear();
            return;
        }
        let svc = self.svc.clone();
        self.search_hits = svc.search(&q, 200).unwrap_or_default();
    }

    pub fn toast(&mut self, now: f64, tone: crate::theme::Tone, text: impl Into<String>) {
        self.shell.toast(now, tone, text);
    }

    /// Drain the event bus. Called once per frame.
    pub fn pump_events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            match &ev {
                Event::Log {
                    level,
                    target,
                    message,
                } => {
                    self.logs.push((level.clone(), target.clone(), message.clone()));
                    if self.logs.len() > 2000 {
                        self.logs.remove(0);
                    }
                }
                Event::JobDone { ok, message, .. } => {
                    let tone = if *ok {
                        crate::theme::Tone::Ok
                    } else {
                        crate::theme::Tone::Err
                    };
                    self.shell.toast(0.0, tone, message.clone());
                    // Refresh whatever the job may have changed.
                    match self.shell.tab {
                        Tab::Pools => self.load_pools(),
                        Tab::Sync => self.load_jobs(),
                        Tab::Mounts => self.load_mounts(),
                        Tab::Dashboard => self.load_dashboard(),
                        _ => {}
                    }
                }
                Event::Mount {
                    mountpoint,
                    error: Some(e),
                    ..
                } => {
                    self.shell
                        .toast(0.0, crate::theme::Tone::Err, format!("{mountpoint}: {e}"));
                }
                _ => {}
            }
            out.push(ev);
        }
        out
    }
}
