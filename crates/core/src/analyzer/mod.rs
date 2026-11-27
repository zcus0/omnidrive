//! Metadata index, usage breakdown, largest files and duplicates.
//!
//! Works on local folders, pools and cloud providers. Provider listings are
//! metadata only — analysing never downloads file bodies.

pub mod hash;
use crate::pool::Pool;
use crate::Result;
use crate::cloud::StorageProvider;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileMeta {
    pub path: String,
    pub size: u64,
    pub modified_secs: Option<u64>,
    pub ext: String,
    pub hash: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub files: Vec<FileMeta>,
    pub total_bytes: u64,
    pub by_ext: BTreeMap<String, u64>,
    pub by_month: BTreeMap<String, u64>,
    pub by_category: BTreeMap<String, u64>,
}

fn month_of(secs: u64) -> String {
    // civil date from days (Howard Hinnant algorithm)
    let z = (secs / 86400) as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yy = if m <= 2 { y + 1 } else { y };
    format!("{yy:04}-{m:02}")
}

/// Coarse media/document categories used by the sunburst chart.
pub fn category_of(ext: &str) -> &'static str {
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "webm" => "Video",
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "wma" | "opus" => "Audio",
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "heic" | "tiff" | "raw" => "Image",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "txt" | "md"
        | "rtf" | "epub" => "Documents",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "dmg" => "Archives",
        "rs" | "go" | "ts" | "tsx" | "js" | "jsx" | "py" | "java" | "c" | "cpp" | "h" | "cs"
        | "rb" | "php" | "html" | "css" | "json" | "yml" | "yaml" | "toml" | "sh" => "Code",
        _ => "Other",
    }
}

impl Analysis {
    /// Analyse a local folder. `with_hash` enables duplicate detection
    /// (SHA-256 of every file — slower but exact).
    pub fn from_local(root: &Path, with_hash: bool) -> Result<Self> {
        let mut a = Self::default();
        for p in crate::walk_files(root) {
            let md = p.metadata()?;
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| "(none)".into());
            let mt = md.modified().ok().and_then(|t| {
                t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
            });
            let hash = if with_hash {
                Some(hash::sha256_hex(&std::fs::read(&p)?))
            } else {
                None
            };
            a.push(FileMeta {
                path: rel,
                size: md.len(),
                modified_secs: mt,
                ext,
                hash,
            });
        }
        Ok(a)
    }

    /// Analyse every file of a pool (deduplicated by path).
    pub fn from_pool(pool: &Pool, with_hash: bool) -> Result<Self> {
        let mut a = Self::default();
        for f in pool.file_index().into_values() {
            let ext = Path::new(&f.path)
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| "(none)".into());
            let hash = if with_hash {
                pool.read_file(&f.path)
                    .ok()
                    .map(|d| hash::sha256_hex(&d))
            } else {
                None
            };
            a.push(FileMeta {
                path: f.path,
                size: f.size,
                modified_secs: f.modified_unix,
                ext,
                hash,
            });
        }
        Ok(a)
    }

    /// Metadata-only: never calls provider.read()
    // shortcut: provider hashes are native (MD5/SHA-1), so they only match other
    // provider hashes - not the local SHA-256 ones.
    pub fn from_provider(p: &dyn StorageProvider) -> Result<Self> {
        let mut a = Self::default();
        for e in p.list_all()? {
            if e.is_dir {
                continue;
            }
            let ext = Path::new(&e.path)
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| "(none)".into());
            a.push(FileMeta {
                path: e.path,
                size: e.size,
                modified_secs: e.modified_secs,
                ext,
                hash: e.hash,
            });
        }
        Ok(a)
    }

    fn push(&mut self, f: FileMeta) {
        self.total_bytes += f.size;
        *self.by_ext.entry(f.ext.clone()).or_default() += f.size;
        *self.by_category
            .entry(category_of(&f.ext).to_string())
            .or_default() += f.size;
        if let Some(m) = f.modified_secs {
            *self.by_month.entry(month_of(m)).or_default() += f.size;
        }
        self.files.push(f);
    }

    pub fn largest(&self, n: usize) -> Vec<&FileMeta> {
        let mut v: Vec<_> = self.files.iter().collect();
        v.sort_by_key(|f| std::cmp::Reverse(f.size));
        v.into_iter().take(n).collect()
    }

    pub fn search(&self, q: &str) -> Vec<&FileMeta> {
        let q = q.to_lowercase();
        self.files
            .iter()
            .filter(|f| f.path.to_lowercase().contains(&q))
            .collect()
    }

    /// Duplicates: same size, then same hash.
    pub fn duplicates(&self) -> Vec<Vec<&FileMeta>> {
        let mut by: BTreeMap<(u64, String), Vec<&FileMeta>> = BTreeMap::new();
        for f in &self.files {
            if let Some(h) = &f.hash {
                by.entry((f.size, h.clone())).or_default().push(f);
            }
        }
        by.into_values().filter(|g| g.len() > 1).collect()
    }

    /// Bytes that could be reclaimed by removing duplicate copies.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.duplicates()
            .iter()
            .map(|g| {
                let size = g.first().map(|f| f.size).unwrap_or(0);
                size * (g.len() as u64 - 1)
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dup_and_largest() {
        let d = std::env::temp_dir().join(format!("omni-an-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.bin"), vec![1u8; 100]).unwrap();
        std::fs::write(d.join("b.bin"), vec![1u8; 100]).unwrap();
        std::fs::write(d.join("c.txt"), b"hi").unwrap();
        let a = Analysis::from_local(&d, true).unwrap();
        assert_eq!(a.duplicates().len(), 1);
        assert_eq!(a.largest(1)[0].size, 100);
        assert_eq!(a.by_ext.get("bin"), Some(&200));
        assert_eq!(a.reclaimable_bytes(), 100);
        assert_eq!(a.by_category.get("Other").copied(), Some(200));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn categories_are_sane() {
        assert_eq!(category_of("mp4"), "Video");
        assert_eq!(category_of("mp3"), "Audio");
        assert_eq!(category_of("pdf"), "Documents");
        assert_eq!(category_of("rs"), "Code");
    }
}
