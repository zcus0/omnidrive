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
#[cfg(test)] mod tests { use super::*; fn dir(n: &str) -> PathBuf { std::env::temp_dir().join(format!("omni-sync-{}-{}", std::process::id(), n)) }
#[test] fn mirror_copies_and_deletes(){ let s=dir("s"); let d=dir("d"); std::fs::create_dir_all(&s).unwrap(); std::fs::create_dir_all(&d).unwrap(); std::fs::write(s.join("a.txt"),"A").unwrap(); std::fs::write(d.join("stale.txt"),"X").unwrap(); let job=SyncJob{name:"t".into(),source:s.clone(),dest:d.clone(),mode:SyncMode::Mirror,conflict:ConflictRule::NewestWins,schedule_cron:Some("0 * * * *".into())}; let r=SyncEngine::run(&job).unwrap(); assert_eq!(r.copied,1); assert_eq!(r.deleted,1); assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(),"A"); let _=std::fs::remove_dir_all(s); let _=std::fs::remove_dir_all(d); }
#[test] fn backup_never_deletes(){ let s=dir("bs"); let d=dir("bd"); std::fs::create_dir_all(&s).unwrap(); std::fs::create_dir_all(&d).unwrap(); std::fs::write(d.join("keep.txt"),"K").unwrap(); let job=SyncJob{name:"t".into(),source:s.clone(),dest:d.clone(),mode:SyncMode::Backup,conflict:ConflictRule::NewestWins,schedule_cron:None}; SyncEngine::run(&job).unwrap(); assert!(d.join("keep.txt").exists()); let _=std::fs::remove_dir_all(s); let _=std::fs::remove_dir_all(d); } }
