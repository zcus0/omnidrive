//! Aggregates for the dashboard and the analyzer, computed in SQL.
//!
//! Doing these in Rust over a fetched row set would mean pulling a million rows
//! across the SQLite boundary; `GROUP BY` costs one scan.

use crate::db::Db;
use omni_core::Result;
use rusqlite::Connection;

/// One labelled total.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bucket {
    pub label: String,
    pub bytes: u64,
    pub files: u64,
}

/// A backend's footprint.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BackendStats {
    pub backend: String,
    pub bytes: u64,
    pub files: u64,
}

/// Everything the dashboard needs in one go.
#[derive(Debug, Clone, Default)]
pub struct Totals {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub by_category: Vec<Bucket>,
    pub by_backend: Vec<BackendStats>,
    /// Growth over the last 30 days, from `indexed_at`.
    pub recent_bytes: u64,
    pub recent_files: u64,
}

impl Totals {
    /// Average file size, for a "typical file" line.
    pub fn mean_size(&self) -> u64 {
        if self.files == 0 {
            0
        } else {
            self.bytes / self.files
        }
    }
}

fn buckets(conn: &Connection, sql: &str) -> Result<Vec<Bucket>> {
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| omni_core::Error::Other(format!("preparing stats: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Bucket {
                label: r.get::<_, String>(0)?,
                bytes: r.get::<_, i64>(1)? as u64,
                files: r.get::<_, i64>(2)? as u64,
            })
        })
        .map_err(|e| omni_core::Error::Other(format!("running stats: {e}")))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| omni_core::Error::Other(format!("reading stats: {e}")))?);
    }
    Ok(out)
}

/// Totals across the whole index.
pub fn totals(db: &Db) -> Result<Totals> {
    db.read(|conn| {
        let (bytes, files, dirs): (i64, i64, i64) = conn
            .query_row(
                "SELECT COALESCE(SUM(size),0),
                        COALESCE(SUM(CASE WHEN is_dir=0 THEN 1 ELSE 0 END),0),
                        COALESCE(SUM(CASE WHEN is_dir=1 THEN 1 ELSE 0 END),0)
                 FROM entries",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| omni_core::Error::Other(format!("totals: {e}")))?;

        let by_category = buckets(
            conn,
            "SELECT COALESCE(NULLIF(category,''),'Other'), COALESCE(SUM(size),0), COUNT(*)
             FROM entries WHERE is_dir=0
             GROUP BY 1 ORDER BY 2 DESC",
        )?;

        let mut stmt = conn
            .prepare(
                "SELECT backend, COALESCE(SUM(size),0), COUNT(*)
                 FROM entries WHERE is_dir=0 GROUP BY 1 ORDER BY 2 DESC",
            )
            .map_err(|e| omni_core::Error::Other(format!("preparing backend stats: {e}")))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BackendStats {
                    backend: r.get(0)?,
                    bytes: r.get::<_, i64>(1)? as u64,
                    files: r.get::<_, i64>(2)? as u64,
                })
            })
            .map_err(|e| omni_core::Error::Other(format!("backend stats: {e}")))?;
        let mut by_backend = Vec::new();
        for row in rows {
            by_backend.push(row.map_err(|e| omni_core::Error::Other(format!("reading: {e}")))?);
        }

        let cutoff = omni_core::paths::now_unix().saturating_sub(30 * 86_400) as i64;
        let (recent_bytes, recent_files): (i64, i64) = conn
            .query_row(
                "SELECT COALESCE(SUM(size),0), COUNT(*) FROM entries
                 WHERE is_dir=0 AND indexed_at >= ?1",
                [cutoff],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0, 0));

        Ok(Totals {
            bytes: bytes as u64,
            files: files as u64,
            dirs: dirs as u64,
            by_category,
            by_backend,
            recent_bytes: recent_bytes as u64,
            recent_files: recent_files as u64,
        })
    })
}

/// The biggest files in the index.
pub fn largest(db: &Db, n: usize) -> Result<Vec<(String, String, u64)>> {
    db.read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT backend, path, size FROM entries WHERE is_dir=0
                 ORDER BY size DESC LIMIT ?1",
            )
            .map_err(|e| omni_core::Error::Other(format!("preparing largest: {e}")))?;
        let rows = stmt
            .query_map([n as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u64,
                ))
            })
            .map_err(|e| omni_core::Error::Other(format!("largest: {e}")))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| omni_core::Error::Other(format!("reading: {e}")))?);
        }
        Ok(out)
    })
}

/// Duplicate groups: hashes shared by more than one file.
///
/// Returns (hash, size, paths) for groups that actually reclaim space.
pub fn duplicate_groups(db: &Db, limit: usize) -> Result<Vec<(String, u64, Vec<String>)>> {
    db.read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT hash, size, COUNT(*), SUM(size) as waste, GROUP_CONCAT(path, char(31))
                 FROM entries
                 WHERE is_dir=0 AND hash IS NOT NULL
                 GROUP BY hash HAVING COUNT(*) > 1
                 ORDER BY waste DESC LIMIT ?1",
            )
            .map_err(|e| omni_core::Error::Other(format!("preparing duplicates: {e}")))?;
        let rows = stmt
            .query_map([limit as i64], |r| {
                let hash: String = r.get(0)?;
                let size: i64 = r.get(1)?;
                let joined: String = r.get(4)?;
                Ok((hash, size as u64, joined))
            })
            .map_err(|e| omni_core::Error::Other(format!("duplicates: {e}")))?;
        let mut out = Vec::new();
        for row in rows {
            let (hash, size, joined) =
                row.map_err(|e| omni_core::Error::Other(format!("reading: {e}")))?;
            // char(31) is a unit separator: it cannot appear in a path.
            let paths: Vec<String> = joined.split('\u{1f}').map(|s| s.to_string()).collect();
            out.push((hash, size, paths));
        }
        Ok(out)
    })
}

/// Bytes wasted by duplicates.
pub fn duplicate_waste(db: &Db) -> Result<u64> {
    db.read(|conn| {
        let waste: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(size * (c - 1)), 0) FROM (
                    SELECT hash, size, COUNT(*) AS c FROM entries
                    WHERE is_dir=0 AND hash IS NOT NULL
                    GROUP BY hash HAVING COUNT(*) > 1
                 )",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok(waste as u64)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::IndexEntry;

    fn seeded() -> Db {
        let db = Db::in_memory().unwrap();
        let mut a = IndexEntry::new("b1", "photos/a.jpg")
            .with_size(1000)
            .with_category("Image");
        a.hash = Some("h1".into());
        let mut b = IndexEntry::new("b2", "backup/a.jpg")
            .with_size(1000)
            .with_category("Image");
        b.hash = Some("h1".into());
        let c = IndexEntry::new("b1", "video.mkv")
            .with_size(5000)
            .with_category("Video");
        let d = IndexEntry::new("b1", "doc.pdf")
            .with_size(500)
            .with_category("Document");
        db.upsert_many(&[a, b, c, d, IndexEntry::new("b1", "photos").dir()])
            .unwrap();
        db
    }

    #[test]
    fn totals_count_files_and_dirs_separately() {
        let db = seeded();
        let t = totals(&db).unwrap();
        assert_eq!(t.files, 4);
        assert_eq!(t.dirs, 1);
        assert_eq!(t.bytes, 7500);
        assert_eq!(t.mean_size(), 1875);
    }

    #[test]
    fn category_buckets_are_ordered_by_size() {
        let db = seeded();
        let t = totals(&db).unwrap();
        assert_eq!(t.by_category[0].label, "Video");
        assert_eq!(t.by_category[0].bytes, 5000);
        for w in t.by_category.windows(2) {
            assert!(w[0].bytes >= w[1].bytes);
        }
    }

    #[test]
    fn backend_buckets_separate_accounts() {
        let db = seeded();
        let t = totals(&db).unwrap();
        assert_eq!(t.by_backend.len(), 2);
        let b1 = t.by_backend.iter().find(|b| b.backend == "b1").unwrap();
        assert_eq!(b1.files, 3);
        assert_eq!(b1.bytes, 6500);
    }

    #[test]
    fn largest_returns_the_biggest_first() {
        let db = seeded();
        let top = largest(&db, 2).unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].1, "video.mkv");
        assert_eq!(top[0].2, 5000);
        assert!(top[0].2 >= top[1].2);
    }

    #[test]
    fn duplicate_groups_need_two_files_with_one_hash() {
        let db = seeded();
        let groups = duplicate_groups(&db, 10).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "h1");
        assert_eq!(groups[0].2.len(), 2);
        assert!(groups[0].2.contains(&"photos/a.jpg".to_string()));
        assert!(groups[0].2.contains(&"backup/a.jpg".to_string()));
    }

    #[test]
    fn duplicate_waste_counts_only_the_extra_copies() {
        let db = seeded();
        assert_eq!(duplicate_waste(&db).unwrap(), 1000);
    }

    #[test]
    fn an_empty_index_reports_zeros_not_errors() {
        let db = Db::in_memory().unwrap();
        let t = totals(&db).unwrap();
        assert_eq!(t.files, 0);
        assert_eq!(t.bytes, 0);
        assert_eq!(t.mean_size(), 0);
        assert!(t.by_category.is_empty());
        assert!(largest(&db, 5).unwrap().is_empty());
        assert_eq!(duplicate_waste(&db).unwrap(), 0);
        assert!(duplicate_groups(&db, 5).unwrap().is_empty());
    }

    #[test]
    fn unhashed_files_are_not_duplicates() {
        let db = Db::in_memory().unwrap();
        db.upsert_many(&[
            IndexEntry::new("b1", "a.txt").with_size(10),
            IndexEntry::new("b1", "b.txt").with_size(10),
        ])
        .unwrap();
        assert!(duplicate_groups(&db, 10).unwrap().is_empty());
    }

    #[test]
    fn recent_growth_is_tracked() {
        let db = seeded();
        let t = totals(&db).unwrap();
        // Everything was just indexed, so all of it is "recent".
        assert_eq!(t.recent_files, 4);
        assert_eq!(t.recent_bytes, 7500);
    }
}
