use crate::Result; use serde::{Deserialize, Serialize}; use std::path::{Path, PathBuf};
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)] pub enum SyncMode { Mirror, Bidirectional, Backup }
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)] pub enum ConflictRule { NewestWins, SourceWins, KeepBoth }
#[derive(Debug, Clone, Serialize, Deserialize)] pub struct SyncJob { pub name: String, pub source: PathBuf, pub dest: PathBuf, pub mode: SyncMode, pub conflict: ConflictRule, pub schedule_cron: Option<String> } // schedule is data only; execution by OS scheduler / app timer
#[derive(Debug, Default, Clone, Serialize, Deserialize)] pub struct SyncReport { pub copied: usize, pub deleted: usize, pub skipped: usize, pub conflicts: usize, pub bytes: u64 }
fn rels(root: &Path) -> Vec<PathBuf> { crate::walk_files(root).iter().map(|p| p.strip_prefix(root).unwrap().to_path_buf()).collect() }
fn mtime(p: &Path) -> u64 { p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0) }
fn copy_one(src: &Path, dst: &Path, rep: &mut SyncReport) -> Result<()> { if let Some(par) = dst.parent() { std::fs::create_dir_all(par)?; } let n = std::fs::copy(src, dst)?; rep.copied += 1; rep.bytes += n; Ok(()) }
pub struct SyncEngine;
impl SyncEngine {
 pub fn run(job: &SyncJob) -> Result<SyncReport> { let mut rep = SyncReport::default(); std::fs::create_dir_all(&job.dest)?; let src_files = rels(&job.source);
  for rel in &src_files { let s = job.source.join(rel); let d = job.dest.join(rel);
   if !d.exists() { copy_one(&s, &d, &mut rep)?; continue; }
   let (ss, ds) = (s.metadata()?.len(), d.metadata()?.len());
   if ss == ds && mtime(&s) == mtime(&d) { rep.skipped += 1; continue; }
   match job.mode { SyncMode::Backup => { rep.skipped += 1; } // backup never overwrites/deletes
    SyncMode::Mirror => { copy_one(&s, &d, &mut rep)?; }
    SyncMode::Bidirectional => { rep.conflicts += 1; match job.conflict { ConflictRule::SourceWins => copy_one(&s, &d, &mut rep)?, ConflictRule::NewestWins => if mtime(&s) >= mtime(&d) { copy_one(&s, &d, &mut rep)?; } else { copy_one(&d, &s, &mut rep)?; }, ConflictRule::KeepBoth => { let bak = d.with_extension("conflict"); std::fs::copy(&d, bak)?; copy_one(&s, &d, &mut rep)?; } } } } }
  if job.mode == SyncMode::Bidirectional { for rel in rels(&job.dest) { let d = job.dest.join(&rel); let s = job.source.join(&rel); if !s.exists() { copy_one(&d, &s, &mut rep)?; } } }
  if job.mode == SyncMode::Mirror { for rel in rels(&job.dest) { if !job.source.join(&rel).exists() { std::fs::remove_file(job.dest.join(&rel))?; rep.deleted += 1; } } }
  Ok(rep) }
}
#[cfg(test)] mod tests { use super::*; fn dir(n: &str) -> PathBuf { std::env::temp_dir().join(format!("omni-sync-{}-{}", std::process::id(), n)) }#[test] fn mirror_copies_and_deletes(){ let s=dir("s"); let d=dir("d"); std::fs::create_dir_all(&s).unwrap(); std::fs::create_dir_all(&d).unwrap(); std::fs::write(s.join("a.txt"),"A").unwrap(); std::fs::write(d.join("stale.txt"),"X").unwrap(); let job=SyncJob{name:"t".into(),source:s.clone(),dest:d.clone(),mode:SyncMode::Mirror,conflict:ConflictRule::NewestWins,schedule_cron:Some("0 * * * *".into())}; let r=SyncEngine::run(&job).unwrap(); assert_eq!(r.copied,1); assert_eq!(r.deleted,1); assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(),"A"); let _=std::fs::remove_dir_all(s); let _=std::fs::remove_dir_all(d); }
#[test] fn backup_never_deletes(){ let s=dir("bs"); let d=dir("bd"); std::fs::create_dir_all(&s).unwrap(); std::fs::create_dir_all(&d).unwrap(); std::fs::write(d.join("keep.txt"),"K").unwrap(); let job=SyncJob{name:"t".into(),source:s.clone(),dest:d.clone(),mode:SyncMode::Backup,conflict:ConflictRule::NewestWins,schedule_cron:None}; SyncEngine::run(&job).unwrap(); assert!(d.join("keep.txt").exists()); let _=std::fs::remove_dir_all(s); let _=std::fs::remove_dir_all(d); } }

// ---------- Job store (persisted sync jobs + run history) ----------
use crate::store;

/// A sync job plus its scheduling state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobConfig {
    pub job: SyncJob,
    pub enabled: bool,
    pub last_run_unix: Option<u64>,
    pub last_result: Option<String>,
}

impl JobConfig {
    pub fn new(job: SyncJob) -> Self {
        Self { job, enabled: true, last_run_unix: None, last_result: None }
    }
}

/// One entry of the run history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub job: String,
    pub ran_unix: u64,
    pub ok: bool,
    pub copied: usize,
    pub deleted: usize,
    pub skipped: usize,
    pub conflicts: usize,
    pub bytes: u64,
    pub message: String,
}

/// Persists sync jobs (`sync-jobs.json`) and their history (`sync-history.json`).
#[derive(Debug, Clone)]
pub struct JobStore {
    jobs_path: std::path::PathBuf,
    history_path: std::path::PathBuf,
}

impl Default for JobStore {
    fn default() -> Self { Self::new() }
}

impl JobStore {
    pub fn new() -> Self {
        Self {
            jobs_path: store::data_dir().join("sync-jobs.json"),
            history_path: store::data_dir().join("sync-history.json"),
        }
    }

    pub fn at(dir: std::path::PathBuf) -> Self {
        Self { jobs_path: dir.join("sync-jobs.json"), history_path: dir.join("sync-history.json") }
    }

    pub fn list(&self) -> Vec<JobConfig> {
        store::read_json::<Vec<JobConfig>>(&self.jobs_path).unwrap_or_default()
    }

    pub fn save(&self, cfg: &JobConfig) -> crate::Result<()> {
        let mut list = self.list();
        match list.iter_mut().find(|c| c.job.name == cfg.job.name) {
            Some(slot) => *slot = cfg.clone(),
            None => list.push(cfg.clone()),
        }
        store::write_json(&self.jobs_path, &list)
    }

    pub fn delete(&self, name: &str) -> crate::Result<()> {
        let mut list = self.list();
        list.retain(|c| c.job.name != name);
        store::write_json(&self.jobs_path, &list)
    }

    pub fn history(&self, n: usize) -> Vec<HistoryEntry> {
        let mut h = store::read_json::<Vec<HistoryEntry>>(&self.history_path).unwrap_or_default();
        h.reverse();
        h.truncate(n);
        h
    }

    /// Run a job and record the outcome in the history.
    pub fn run(&self, name: &str) -> crate::Result<HistoryEntry> {
        let mut cfg = self
            .list()
            .into_iter()
            .find(|c| c.job.name == name)
            .ok_or_else(|| crate::OmniError::NotFound(format!("sync job '{name}'")))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let entry = match SyncEngine::run(&cfg.job) {
            Ok(r) => HistoryEntry {
                job: name.into(),
                ran_unix: now,
                ok: true,
                copied: r.copied,
                deleted: r.deleted,
                skipped: r.skipped,
                conflicts: r.conflicts,
                bytes: r.bytes,
                message: format!("copied {} · deleted {} · skipped {}", r.copied, r.deleted, r.skipped),
            },
            Err(e) => HistoryEntry {
                job: name.into(),
                ran_unix: now,
                ok: false,
                copied: 0,
                deleted: 0,
                skipped: 0,
                conflicts: 0,
                bytes: 0,
                message: e.to_string(),
            },
        };
        cfg.last_run_unix = Some(now);
        cfg.last_result = Some(entry.message.clone());
        self.save(&cfg)?;
        let mut h = store::read_json::<Vec<HistoryEntry>>(&self.history_path).unwrap_or_default();
        h.push(entry.clone());
        if h.len() > 200 { let drop_n = h.len() - 200; h.drain(0..drop_n); }
        store::write_json(&self.history_path, &h)?;
        Ok(entry)
    }
}

#[cfg(test)]
mod jobstore_tests {
    use super::*;

    #[test]
    fn job_store_saves_and_runs() {
        let dir = std::env::temp_dir().join(format!("omni-jobstore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = dir.join("src");
        let d = dir.join("dst");
        std::fs::create_dir_all(&s).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(s.join("a.txt"), b"hello").unwrap();

        let store = JobStore::at(dir.clone());
        let cfg = JobConfig::new(SyncJob {
            name: "job1".into(),
            source: s.clone(),
            dest: d.clone(),
            mode: SyncMode::Mirror,
            conflict: ConflictRule::NewestWins,
            schedule_cron: Some("0 * * * *".into()),
        });
        store.save(&cfg).unwrap();
        assert_eq!(store.list().len(), 1);
        let entry = store.run("job1").unwrap();
        assert!(entry.ok);
        assert_eq!(entry.copied, 1);
        assert!(d.join("a.txt").exists());
        assert_eq!(store.history(10).len(), 1);
        store.delete("job1").unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
