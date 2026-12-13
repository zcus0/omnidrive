//! A sync job and its durable state.
//!
//! Two-way sync needs to remember what the two sides looked like after the last
//! run, otherwise it cannot tell "deleted here" from "new there" and would
//! resurrect deleted files forever.

use omni_core::{Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// One side of a job.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Endpoint {
    pub backend: String,
    pub path: String,
}

impl Endpoint {
    pub fn new(backend: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            backend: backend.into(),
            path: path.into(),
        }
    }
    pub fn display(&self) -> String {
        if self.path.is_empty() {
            self.backend.clone()
        } else {
            format!("{}:{}", self.backend, self.path)
        }
    }
}

/// What the last run did, kept so the UI can show history.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RunRecord {
    pub at: u64,
    pub ok: bool,
    pub message: String,
    pub files_copied: u64,
    pub files_skipped: u64,
    pub files_failed: u64,
    pub bytes: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncJob {
    pub id: String,
    pub name: String,
    pub src: Endpoint,
    pub dst: Endpoint,
    /// mirror | copy | sync | incremental | backup
    #[serde(default = "copy_mode")]
    pub mode: String,
    #[serde(default = "newest")]
    pub conflict: String,
    /// Five-field cron, empty for on-demand only.
    #[serde(default)]
    pub schedule: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub last_run: u64,
    #[serde(default)]
    pub last_ok: bool,
    #[serde(default)]
    pub last_message: String,
    #[serde(default)]
    pub history: Vec<RunRecord>,
    /// Metadata snapshot of both sides after the last successful two-way run.
    #[serde(default)]
    pub state: JobState,
    #[serde(default)]
    pub created_unix: u64,
}

fn copy_mode() -> String {
    "copy".into()
}
fn newest() -> String {
    "newest".into()
}
fn yes() -> bool {
    true
}

/// What both sides looked like last time: path -> (size, mtime).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JobState {
    #[serde(default)]
    pub src: BTreeMap<String, (u64, u64)>,
    #[serde(default)]
    pub dst: BTreeMap<String, (u64, u64)>,
    #[serde(default)]
    pub at: u64,
}

impl SyncJob {
    pub fn new(
        name: impl Into<String>,
        src: Endpoint,
        dst: Endpoint,
        mode: impl Into<String>,
    ) -> Self {
        let name = name.into();
        Self {
            id: omni_core::paths::unique_id(&name),
            name,
            src,
            dst,
            mode: mode.into(),
            conflict: newest(),
            schedule: String::new(),
            enabled: true,
            exclude: Vec::new(),
            include: Vec::new(),
            last_run: 0,
            last_ok: false,
            last_message: String::new(),
            history: Vec::new(),
            state: JobState::default(),
            created_unix: omni_core::paths::now_unix(),
        }
    }

    /// The next scheduled fire, if it has a schedule.
    pub fn next_run(&self) -> Option<u64> {
        if !self.enabled || self.schedule.trim().is_empty() {
            return None;
        }
        crate::schedule::Schedule::parse(&self.schedule)
            .ok()?
            .next_after(omni_core::paths::now_unix())
    }

    pub fn record(&mut self, rec: RunRecord) {
        self.last_run = rec.at;
        self.last_ok = rec.ok;
        self.last_message = rec.message.clone();
        self.history.push(rec);
        // Keep the last 200 runs; more than that is noise.
        if self.history.len() > 200 {
            let drop = self.history.len() - 200;
            self.history.drain(0..drop);
        }
    }

    /// A human description of what this job will do.
    pub fn describe(&self) -> String {
        format!(
            "{} → {} ({})",
            self.src.display(),
            self.dst.display(),
            self.mode
        )
    }
}

/// The persisted job list.
pub struct JobStore {
    path: PathBuf,
}

impl JobStore {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn default_path() -> Self {
        Self::at(omni_core::paths::sub("sync-jobs.json"))
    }

    pub fn list(&self) -> Vec<SyncJob> {
        omni_core::store::read_or_default(&self.path)
    }

    pub fn get(&self, id: &str) -> Option<SyncJob> {
        self.list().into_iter().find(|j| j.id == id)
    }

    pub fn save(&self, job: &SyncJob) -> Result<()> {
        let mut all = self.list();
        match all.iter_mut().position(|j| j.id == job.id) {
            Some(i) => all[i] = job.clone(),
            None => all.push(job.clone()),
        }
        omni_core::store::write_json(&self.path, &all)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let mut all = self.list();
        all.retain(|j| j.id != id);
        omni_core::store::write_json(&self.path, &all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_ids_are_stable_and_unique() {
        let a = SyncJob::new(
            "My Backup",
            Endpoint::new("b1", ""),
            Endpoint::new("b2", ""),
            "copy",
        );
        assert!(a.id.starts_with("my_backup-"), "id was {}", a.id);
        // Two jobs made back to back must not share an id.
        let b = SyncJob::new(
            "My Backup",
            Endpoint::new("b1", ""),
            Endpoint::new("b2", ""),
            "copy",
        );
        assert_ne!(a.id, b.id);
        assert_eq!(a.mode, "copy");
        assert!(a.enabled);
        assert_eq!(a.conflict, "newest");
    }

    #[test]
    fn history_is_capped() {
        let mut j = SyncJob::new(
            "j",
            Endpoint::new("a", ""),
            Endpoint::new("b", ""),
            "copy",
        );
        for i in 0..250u64 {
            j.record(RunRecord {
                at: i,
                ok: true,
                message: format!("run {i}"),
                ..Default::default()
            });
        }
        assert_eq!(j.history.len(), 200);
        assert_eq!(j.history.last().unwrap().at, 249);
        assert_eq!(j.last_run, 249);
    }

    #[test]
    fn store_roundtrips() {
        let d = std::env::temp_dir().join(format!("omni-jobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = JobStore::at(d.join("jobs.json"));
        let j = SyncJob::new("A", Endpoint::new("x", "p"), Endpoint::new("y", "q"), "mirror");
        store.save(&j).unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.get(&j.id).unwrap().dst.path, "q");
        store.delete(&j.id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn next_run_needs_a_schedule_and_enabled() {
        let mut j = SyncJob::new("j", Endpoint::new("a", ""), Endpoint::new("b", ""), "copy");
        assert!(j.next_run().is_none());
        j.schedule = "0 3 * * *".into();
        assert!(j.next_run().is_some());
        j.enabled = false;
        assert!(j.next_run().is_none());
        j.enabled = true;
        j.schedule = "not a cron".into();
        assert!(j.next_run().is_none());
    }

    #[test]
    fn endpoints_describe_themselves() {
        assert_eq!(Endpoint::new("drive", "").display(), "drive");
        assert_eq!(Endpoint::new("drive", "a/b").display(), "drive:a/b");
    }

    #[test]
    fn two_way_state_persists() {
        let d = std::env::temp_dir().join(format!("omni-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = JobStore::at(d.join("jobs.json"));
        let mut j = SyncJob::new("s", Endpoint::new("a", ""), Endpoint::new("b", ""), "sync");
        j.state.src.insert("x.txt".into(), (10, 100));
        store.save(&j).unwrap();
        let back = store.get(&j.id).unwrap();
        assert_eq!(back.state.src.get("x.txt"), Some(&(10, 100)));
        let _ = std::fs::remove_dir_all(d);
    }
}
