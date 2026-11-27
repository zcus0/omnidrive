//! Explorer engine: browse and move files between local folders, pools and
//! cloud remotes with one unified API.

use crate::cloud::{RcloneProvider, StorageProvider};
use crate::pool::Pool;
use crate::sources::{Source, SourceKind};
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One row of a directory listing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    /// Path relative to the source root.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_unix: Option<u64>,
    /// For pools: which member disks hold a copy.
    pub copies: Vec<String>,
    /// For pools: file has fewer copies than the duplication level.
    pub degraded: bool,
}

/// Result of a copy/move operation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CopyReport {
    pub files: usize,
    pub bytes: u64,
    pub skipped: usize,
    pub errors: Vec<String>,
}

fn join_rel(root: &Path, rel: &str) -> PathBuf {
    root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
}

fn modified_of(meta: &std::fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

/// List a directory of a local folder source.
pub fn list_local(root: &Path, rel: &str) -> Result<Vec<Entry>> {
    let dir = join_rel(root, rel);
    let mut out = Vec::new();
    let rd = std::fs::read_dir(&dir)
        .map_err(|e| OmniError::NotFound(format!("{}: {e}", dir.display())))?;
    for e in rd.flatten() {
        let meta = match e.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let name = e.file_name().to_string_lossy().to_string();
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        out.push(Entry {
            name,
            path,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified_unix: modified_of(&meta),
            copies: Vec::new(),
            degraded: false,
        });
    }
    out.sort_by(|a, b| (b.is_dir, a.name.to_lowercase()).cmp(&(a.is_dir, b.name.to_lowercase())));
    Ok(out)
}

/// List a directory inside a pool (merged view of all member disks).
pub fn list_pool(pool: &Pool, rel: &str) -> Result<Vec<Entry>> {
    let files = pool.list_files(rel);
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen_dirs: std::collections::BTreeSet<String> = Default::default();
    for f in files {
        let rest = f.path.strip_prefix(rel).unwrap_or(&f.path).trim_start_matches('/');
        if rest.is_empty() {
            continue;
        }
        if let Some((dir, _)) = rest.split_once('/') {
            let dir_path = if rel.is_empty() {
                dir.to_string()
            } else {
                format!("{rel}/{dir}")
            };
            if seen_dirs.insert(dir_path.clone()) {
                entries.push(Entry {
                    name: dir.to_string(),
                    path: dir_path,
                    is_dir: true,
                    size: 0,
                    modified_unix: None,
                    copies: Vec::new(),
                    degraded: false,
                });
            }
            continue;
        }
        entries.push(Entry {
            name: rest.to_string(),
            path: f.path.clone(),
            is_dir: false,
            size: f.size,
            modified_unix: f.modified_unix,
            copies: f.copies.clone(),
            degraded: f.degraded,
        });
    }
    entries.sort_by(|a, b| (b.is_dir, a.name.to_lowercase()).cmp(&(a.is_dir, b.name.to_lowercase())));
    Ok(entries)
}

/// List a directory of a cloud remote.
pub fn list_remote(remote: &str, rel: &str) -> Result<Vec<Entry>> {
    let provider = RcloneProvider::new(remote);
    let raw = provider.list(rel)?;
    Ok(raw
        .into_iter()
        .map(|e| {
            let name = e
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&e.path)
                .to_string();
            Entry {
                name,
                path: e.path,
                is_dir: e.is_dir,
                size: e.size,
                modified_unix: e.modified_secs,
                copies: Vec::new(),
                degraded: false,
            }
        })
        .collect())
}

/// List a directory of any source.
pub fn list(source: &Source, pool: Option<&Pool>, rel: &str) -> Result<Vec<Entry>> {
    match source.kind {
        SourceKind::Local => list_local(Path::new(&source.target), rel),
        SourceKind::Pool => {
            let pool = pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            list_pool(pool, rel)
        }
        SourceKind::Remote => list_remote(&source.target, rel),
    }
}

/// Create a folder inside a source.
pub fn mkdir(source: &Source, pool: Option<&Pool>, rel: &str, name: &str) -> Result<()> {
    match source.kind {
        SourceKind::Local => {
            let path = join_rel(Path::new(&source.target), &join_path(rel, name));
            std::fs::create_dir_all(path)?;
            Ok(())
        }
        SourceKind::Pool => {
            let pool = pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            for d in &pool.disks {
                let p = pool.pool_root(d).join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                std::fs::create_dir_all(p)?;
            }
            Ok(())
        }
        SourceKind::Remote => {
            let provider = RcloneProvider::new(&source.target);
            provider.write(&join_path(rel, name).trim_end_matches('/').to_string(), b"")
        }
    }
}

/// Rename or move an entry inside a source.
pub fn rename(source: &Source, pool: Option<&Pool>, from: &str, to: &str) -> Result<()> {
    match source.kind {
        SourceKind::Local => {
            let root = Path::new(&source.target);
            let src = join_rel(root, from);
            let dst = join_rel(root, to);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(src, dst)?;
            Ok(())
        }
        SourceKind::Pool => {
            let pool = pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            pool.rename_file(from, to)
        }
        SourceKind::Remote => {
            let provider = RcloneProvider::new(&source.target);
            let data = provider.read(from)?;
            provider.write(to, &data)?;
            provider.delete(from)?;
            Ok(())
        }
    }
}

/// Delete an entry (file or folder) inside a source.
pub fn delete(source: &Source, pool: Option<&Pool>, rel: &str) -> Result<()> {
    match source.kind {
        SourceKind::Local => {
            let path = join_rel(Path::new(&source.target), rel);
            if path.is_dir() {
                std::fs::remove_dir_all(path)?;
            } else {
                std::fs::remove_file(path)?;
            }
            Ok(())
        }
        SourceKind::Pool => {
            let pool = pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let files: Vec<String> = pool
                .file_index()
                .into_keys()
                .filter(|k| k == rel || k.starts_with(&format!("{rel}/")))
                .collect();
            for f in files {
                pool.delete_file(&f)?;
            }
            Ok(())
        }
        SourceKind::Remote => {
            let provider = RcloneProvider::new(&source.target);
            provider.delete(rel)
        }
    }
}

fn join_path(rel: &str, name: &str) -> String {
    if rel.is_empty() {
        name.to_string()
    } else {
        format!("{rel}/{name}")
    }
}

/// Destination path for a copy: when the destination is an existing folder the
/// source file name is appended (drag & drop semantics).
fn resolve_target(root: &Path, dst_path: &str, src_name: &str) -> PathBuf {
    let candidate = join_rel(root, dst_path);
    if candidate.is_dir() {
        candidate.join(src_name)
    } else {
        candidate
    }
}

/// Is `path` a directory inside the pool (i.e. do files live below it)?
fn pool_is_dir(pool: &Pool, path: &str) -> bool {
    let p = path.trim_matches('/');
    if p.is_empty() {
        return true;
    }
    pool.file_index()
        .keys()
        .any(|k| k.starts_with(&format!("{p}/")))
}

/// Build the destination path for a copy inside a pool / remote.
fn join_dest(pool: Option<&Pool>, dst_path: &str, name: &str) -> String {
    let base = dst_path.trim_matches('/');
    if base.is_empty() {
        return name.to_string();
    }
    if dst_path.ends_with('/') {
        return format!("{base}/{name}");
    }
    match pool {
        Some(p) if pool_is_dir(p, base) => format!("{base}/{name}"),
        _ => base.to_string(),
    }
}

/// Copy a file or folder from one source to another.
pub fn copy(
    src_source: &Source,
    src_pool: Option<&Pool>,
    src_path: &str,
    dst_source: &Source,
    dst_pool: Option<&Pool>,
    dst_path: &str,
) -> Result<CopyReport> {
    let mut report = CopyReport::default();
    let src_name = src_path.rsplit('/').next().unwrap_or(src_path).to_string();
    match (src_source.kind, dst_source.kind) {
        (SourceKind::Local, SourceKind::Local) => {
            let from = join_rel(Path::new(&src_source.target), src_path);
            let to = resolve_target(Path::new(&dst_source.target), dst_path, &src_name);
            copy_path(&from, &to, &mut report)?;
        }
        (SourceKind::Local, SourceKind::Pool) => {
            let pool = dst_pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let from = join_rel(Path::new(&src_source.target), src_path);
            let base = dst_path.trim_matches('/');
            if from.is_dir() {
                for p in crate::walk_files(&from) {
                    let rel = p
                        .strip_prefix(&from)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    let target = if base.is_empty() {
                        rel.clone()
                    } else {
                        format!("{base}/{rel}")
                    };
                    let size = p.metadata().map(|m| m.len()).unwrap_or(0);
                    pool.import_file(&target, &p)?;
                    report.files += 1;
                    report.bytes += size;
                }
            } else {
                let target = join_dest(Some(pool), dst_path, &src_name);
                let size = from.metadata().map(|m| m.len()).unwrap_or(0);
                pool.import_file(&target, &from)?;
                report.files += 1;
                report.bytes += size;
            }
        }
        (SourceKind::Pool, SourceKind::Local) => {
            let pool = src_pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let to = resolve_target(Path::new(&dst_source.target), dst_path, &src_name);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let data = pool.read_file(src_path)?;
            report.bytes = data.len() as u64;
            std::fs::write(&to, &data)?;
            report.files += 1;
        }
        (SourceKind::Pool, SourceKind::Pool) => {
            let src = src_pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let dst = dst_pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let target = join_dest(Some(dst), dst_path, &src_name);
            let data = src.read_file(src_path)?;
            dst.import_bytes(&target, &data)?;
            report.files += 1;
            report.bytes = data.len() as u64;
        }
        (SourceKind::Remote, SourceKind::Local) => {
            let provider = RcloneProvider::new(&src_source.target);
            let data = provider.read(src_path)?;
            let to = resolve_target(Path::new(&dst_source.target), dst_path, &src_name);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&to, &data)?;
            report.files += 1;
            report.bytes = data.len() as u64;
        }
        (SourceKind::Remote, SourceKind::Pool) => {
            let provider = RcloneProvider::new(&src_source.target);
            let dst = dst_pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let target = join_dest(Some(dst), dst_path, &src_name);
            let data = provider.read(src_path)?;
            dst.import_bytes(&target, &data)?;
            report.files += 1;
            report.bytes = data.len() as u64;
        }
        (SourceKind::Local, SourceKind::Remote) => {
            let from = join_rel(Path::new(&src_source.target), src_path);
            let provider = RcloneProvider::new(&dst_source.target);
            let target = join_dest(None, dst_path, &src_name);
            let data = std::fs::read(&from)?;
            provider.write(&target, &data)?;
            report.files += 1;
            report.bytes = data.len() as u64;
        }
        (SourceKind::Pool, SourceKind::Remote) => {
            let src = src_pool.ok_or_else(|| OmniError::NotFound("pool not found".into()))?;
            let provider = RcloneProvider::new(&dst_source.target);
            let target = join_dest(None, dst_path, &src_name);
            let data = src.read_file(src_path)?;
            provider.write(&target, &data)?;
            report.files += 1;
            report.bytes = data.len() as u64;
        }
        (SourceKind::Remote, SourceKind::Remote) => {
            let provider = RcloneProvider::new(&src_source.target);
            let data = provider.read(src_path)?;
            let dst = RcloneProvider::new(&dst_source.target);
            dst.write(dst_path, &data)?;
            report.files += 1;
            report.bytes = data.len() as u64;
        }
    }
    Ok(report)
}

fn copy_path(from: &Path, to: &Path, report: &mut CopyReport) -> Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            let child = e.path();
            let target = to.join(e.file_name());
            copy_path(&child, &target, report)?;
        }
    } else {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let n = std::fs::copy(from, to)?;
        report.files += 1;
        report.bytes += n;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::Pool;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("omni-exp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn list_local_folder() {
        let root = tmp("list");
        std::fs::write(root.join("a.txt"), b"12345").unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let entries = list_local(&root, "").unwrap();
        assert_eq!(entries.len(), 2);
        let file = entries.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!(file.size, 5);
        assert!(!file.is_dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_between_local_and_pool() {
        let root = tmp("copy");
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("f.bin"), vec![1u8; 100]).unwrap();

        let mut pool = Pool::new("p");
        pool.add_disk("d1", "D1", root.join("pd1")).unwrap();
        pool.duplication = 1;

        let local = Source::local("L", &src);
        let pool_src = Source::pool("p", "P", &pool.id);
        let rep = copy(&local, None, "f.bin", &pool_src, Some(&pool), "f.bin").unwrap();
        assert_eq!(rep.files, 1);
        assert_eq!(pool.read_file("f.bin").unwrap().len(), 100);

        let back = root.join("back");
        std::fs::create_dir_all(&back).unwrap();
        let local2 = Source::local("B", &back);
        copy(&pool_src, Some(&pool), "f.bin", &local2, None, "out.bin").unwrap();
        assert!(back.join("out.bin").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
