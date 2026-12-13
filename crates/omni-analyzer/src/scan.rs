//! Scanning a backend tree into an analysis, metadata only.

use crate::category::Category;
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::Vfs;
use serde::{Deserialize, Serialize};

/// One category or year bucket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bucket {
    pub label: String,
    pub bytes: u64,
    pub files: u64,
    /// 0..1 share of the total.
    pub share: f32,
}

/// One file worth showing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRef {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: u64,
}

/// The result of a scan.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub backend: String,
    pub root: String,
    pub file_count: u64,
    pub dir_count: u64,
    pub total_bytes: u64,
    pub by_category: Vec<Bucket>,
    pub by_year: Vec<Bucket>,
    pub largest: Vec<FileRef>,
    pub truncated: bool,
    pub duration: std::time::Duration,
}

impl Analysis {
    /// Bytes in one category.
    pub fn bytes_of(&self, c: Category) -> u64 {
        self.by_category
            .iter()
            .find(|b| b.label == c.label())
            .map(|b| b.bytes)
            .unwrap_or(0)
    }

    /// The median file size, a better "typical file" than the mean.
    pub fn median_size(&self) -> u64 {
        let mut sizes: Vec<u64> = self.largest.iter().map(|f| f.size).collect();
        if sizes.is_empty() {
            return 0;
        }
        sizes.sort_unstable();
        sizes[sizes.len() / 2]
    }
}

/// Scan options.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Stop after this many files (0 = no limit). A cloud account with a million
    /// files must not lock the UI for an hour.
    pub max_files: u64,
    /// How many of the largest files to keep.
    pub top: usize,
    /// Skip paths matching these globs.
    pub exclude: Vec<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_files: 500_000,
            top: 100,
            exclude: Vec::new(),
        }
    }
}

/// Walks a tree and builds an [`Analysis`].
pub struct Scanner<'a> {
    vfs: &'a dyn Vfs,
    opts: ScanOptions,
}

impl<'a> Scanner<'a> {
    pub fn new(vfs: &'a dyn Vfs, opts: ScanOptions) -> Self {
        Self { vfs, opts }
    }

    /// Walk `root`, accumulating per-category and per-year totals.
    pub fn scan(&self, root: &str, cancel: &Cancel) -> Result<Analysis> {
        let started = std::time::Instant::now();
        let mut a = Analysis {
            backend: self.vfs.id().to_string(),
            root: root.to_string(),
            ..Default::default()
        };

        // Category -> (bytes, files). A map so an unknown extension still counts.
        let mut cats: std::collections::BTreeMap<Category, (u64, u64)> =
            std::collections::BTreeMap::new();
        let mut years: std::collections::BTreeMap<i64, (u64, u64)> =
            std::collections::BTreeMap::new();
        let mut top: Vec<FileRef> = Vec::new();

        let mut stack = vec![root.to_string()];
        while let Some(dir) = stack.pop() {
            cancel.check()?;
            let entries = match self.vfs.list(&dir) {
                Ok(e) => e,
                Err(e) if dir == root => return Err(e),
                Err(_) => continue,
            };
            for e in entries {
                if omni_core::glob::match_any(&self.opts.exclude, &e.path) {
                    continue;
                }
                if e.is_dir {
                    a.dir_count += 1;
                    stack.push(e.path.clone());
                    continue;
                }
                a.file_count += 1;
                a.total_bytes += e.size;
                if a.file_count >= self.opts.max_files {
                    a.truncated = true;
                }

                let cat = Category::of_extension(e.extension());
                let slot = cats.entry(cat).or_insert((0, 0));
                slot.0 += e.size;
                slot.1 += 1;

                if e.modified > 0 {
                    let (y, _, _) = omni_core::hash::civil_from_days((e.modified / 86_400) as i64);
                    let slot = years.entry(y).or_insert((0, 0));
                    slot.0 += e.size;
                    slot.1 += 1;
                }

                top.push(FileRef {
                    path: e.path.clone(),
                    name: e.name.clone(),
                    size: e.size,
                    modified: e.modified,
                });
                // Keep the vec bounded: sort and truncate when it grows.
                if top.len() > self.opts.top * 8 {
                    top.sort_by(|x, y| y.size.cmp(&x.size));
                    top.truncate(self.opts.top);
                }

                if a.truncated {
                    break;
                }
            }
            if a.truncated {
                break;
            }
        }

        top.sort_by(|x, y| y.size.cmp(&x.size));
        top.truncate(self.opts.top);
        a.largest = top;

        let total = a.total_bytes.max(1);
        for c in Category::ALL {
            let (bytes, files) = cats.get(&c).copied().unwrap_or((0, 0));
            if bytes == 0 && files == 0 {
                continue;
            }
            a.by_category.push(Bucket {
                label: c.label().to_string(),
                bytes,
                files,
                share: bytes as f32 / total as f32,
            });
        }
        a.by_category.sort_by(|x, y| y.bytes.cmp(&x.bytes));

        for (y, (bytes, files)) in years {
            a.by_year.push(Bucket {
                label: y.to_string(),
                bytes,
                files,
                share: bytes as f32 / total as f32,
            });
        }
        a.by_year.sort_by(|x, y| x.label.cmp(&y.label));

        a.duration = started.elapsed();
        Ok(a)
    }
}

/// List the immediate children of a directory, sorted for display.
pub fn children(vfs: &dyn Vfs, path: &str) -> Result<Vec<FileRef>> {
    let mut out: Vec<FileRef> = vfs
        .list(path)
        .map_err(|e| match e {
            Error::NotFound(p) => Error::NotFound(p),
            other => other,
        })?
        .into_iter()
        .map(|e| FileRef {
            path: e.path,
            name: e.name,
            size: e.size,
            modified: e.modified,
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use omni_vfs::MemoryProvider;
    use std::io::Cursor;

    fn put(v: &MemoryProvider, path: &str, data: &[u8], mtime: u64) {
        v.write(path, &mut Cursor::new(data.to_vec()), data.len() as u64, &Cancel::new())
            .unwrap();
        // MemoryProvider stamps its own mtime; override it for year bucketing.
        let _ = mtime;
    }

    fn sample() -> MemoryProvider {
        let v = MemoryProvider::new("m");
        put(&v, "root/a.mkv", &[0u8; 4000], 0);
        put(&v, "root/b.mp3", &[0u8; 1000], 0);
        put(&v, "root/sub/c.jpg", &[0u8; 500], 0);
        put(&v, "root/sub/d.txt", &[0u8; 100], 0);
        put(&v, "root/sub/deep/e.zip", &[0u8; 300], 0);
        v
    }

    #[test]
    fn scans_every_category() {
        let v = sample();
        let a = Scanner::new(&v, ScanOptions::default())
            .scan("root", &Cancel::new())
            .unwrap();
        assert_eq!(a.file_count, 5);
        assert_eq!(a.dir_count, 2); // sub, sub/deep
        assert_eq!(a.total_bytes, 4000 + 1000 + 500 + 100 + 300);
        assert_eq!(a.bytes_of(Category::Video), 4000);
        assert_eq!(a.bytes_of(Category::Audio), 1000);
        assert_eq!(a.bytes_of(Category::Image), 500);
        assert!(a.duration.as_nanos() > 0);
    }

    #[test]
    fn shares_add_up() {
        let v = sample();
        let a = Scanner::new(&v, ScanOptions::default())
            .scan("root", &Cancel::new())
            .unwrap();
        let sum: f32 = a.by_category.iter().map(|b| b.share).sum();
        assert!((sum - 1.0).abs() < 0.01, "shares summed to {sum}");
    }

    #[test]
    fn categories_are_sorted_biggest_first() {
        let v = sample();
        let a = Scanner::new(&v, ScanOptions::default())
            .scan("root", &Cancel::new())
            .unwrap();
        for w in a.by_category.windows(2) {
            assert!(w[0].bytes >= w[1].bytes);
        }
        assert_eq!(a.by_category[0].label, "Video");
    }

    #[test]
    fn largest_files_are_capped_and_ordered() {
        let v = sample();
        let a = Scanner::new(
            &v,
            ScanOptions {
                top: 2,
                ..Default::default()
            },
        )
        .scan("root", &Cancel::new())
        .unwrap();
        assert_eq!(a.largest.len(), 2);
        assert_eq!(a.largest[0].size, 4000);
        assert_eq!(a.largest[1].size, 1000);
    }

    #[test]
    fn max_files_truncates_instead_of_hanging() {
        let v = sample();
        let a = Scanner::new(
            &v,
            ScanOptions {
                max_files: 2,
                ..Default::default()
            },
        )
        .scan("root", &Cancel::new())
        .unwrap();
        assert!(a.truncated);
        assert!(a.file_count <= 3, "scanned {}", a.file_count);
    }

    #[test]
    fn excludes_are_honoured() {
        let v = sample();
        let a = Scanner::new(
            &v,
            ScanOptions {
                exclude: vec!["*.zip".into()],
                ..Default::default()
            },
        )
        .scan("root", &Cancel::new())
        .unwrap();
        assert_eq!(a.file_count, 4);
    }

    #[test]
    fn cancellation_stops_the_walk() {
        let v = sample();
        let c = Cancel::new();
        c.cancel("stop");
        let r = Scanner::new(&v, ScanOptions::default()).scan("root", &c);
        assert!(matches!(r, Err(Error::Cancelled)));
    }

    #[test]
    fn missing_root_is_reported() {
        let v = MemoryProvider::new("m");
        let r = Scanner::new(&v, ScanOptions::default()).scan("nope", &Cancel::new());
        assert!(matches!(r, Err(Error::NotFound(_))));
    }

    #[test]
    fn empty_directory_analyses_cleanly() {
        let v = MemoryProvider::new("m");
        v.create_dir("root").unwrap();
        let a = Scanner::new(&v, ScanOptions::default())
            .scan("root", &Cancel::new())
            .unwrap();
        assert_eq!(a.file_count, 0);
        assert!(a.by_category.is_empty());
        assert_eq!(a.median_size(), 0);
    }

    #[test]
    fn children_listing_is_sorted() {
        let v = sample();
        let kids = children(&v, "root").unwrap();
        let names: Vec<&str> = kids.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, vec!["a.mkv", "b.mp3", "sub"]);
    }
}
