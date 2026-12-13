//! Building and running searches.
//!
//! The query is assembled as SQL with bound parameters — never string
//! concatenation, so a filename containing a quote cannot break or inject.

use omni_core::Result;
use rusqlite::types::Value;
use rusqlite::Connection;

use crate::db::{Db, IndexEntry};

/// How to order results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Size,
    Modified,
    Backend,
}

impl Sort {
    fn column(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::Size => "size",
            Sort::Modified => "mtime",
            Sort::Backend => "backend",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => "Name",
            Sort::Size => "Size",
            Sort::Modified => "Modified",
            Sort::Backend => "Backend",
        }
    }
    pub const ALL: [Sort; 4] = [Sort::Name, Sort::Size, Sort::Modified, Sort::Backend];
}

/// A search.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Substring or glob on the file name. `*` and `?` switch it to glob mode.
    pub text: String,
    /// Restrict to one backend.
    pub backend: Option<String>,
    /// Only files (or only directories).
    pub directories_only: bool,
    pub files_only: bool,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub modified_after: Option<u64>,
    pub modified_before: Option<u64>,
    pub category: Option<String>,
    /// Only entries that have a hash, i.e. files we can deduplicate.
    pub hashed_only: bool,
    pub sort: Option<Sort>,
    pub descending: bool,
    pub limit: u32,
    pub offset: u32,
}

impl Query {
    pub fn new() -> Self {
        Self {
            limit: 500,
            ..Default::default()
        }
    }

    pub fn text(mut self, t: impl Into<String>) -> Self {
        self.text = t.into();
        self
    }

    pub fn backend(mut self, b: impl Into<String>) -> Self {
        self.backend = Some(b.into());
        self
    }

    pub fn files_only(mut self) -> Self {
        self.files_only = true;
        self
    }

    pub fn min_size(mut self, n: u64) -> Self {
        self.min_size = Some(n);
        self
    }

    pub fn largest_first(mut self) -> Self {
        self.sort = Some(Sort::Size);
        self.descending = true;
        self
    }

    pub fn limit(mut self, n: u32) -> Self {
        self.limit = n.clamp(1, 10_000);
        self
    }

    /// Does this query use glob syntax?
    pub fn is_glob(&self) -> bool {
        self.text.contains('*') || self.text.contains('?') || self.text.contains('[')
    }

    /// Turn the query into a WHERE clause and its bound values.
    ///
    /// Every user-supplied value becomes a parameter; only column names and
    /// keywords are ever concatenated.
    pub fn to_where(&self) -> (String, Vec<Value>) {
        let mut clauses: Vec<String> = Vec::new();
        let mut args: Vec<Value> = Vec::new();

        if !self.text.trim().is_empty() {
            if self.is_glob() {
                // SQLite LIKE understands `%` and `_`; translate the glob to it.
                let like = glob_to_like(self.text.trim());
                clauses.push("name LIKE ?".into());
                args.push(Value::Text(like));
            } else {
                // Case-insensitive substring, which is what a search box means.
                clauses.push("name LIKE ?".into());
                args.push(Value::Text(format!("%{}%", self.text.trim())));
            }
        }
        if let Some(b) = &self.backend {
            clauses.push("backend = ?".into());
            args.push(Value::Text(b.clone()));
        }
        if self.directories_only {
            clauses.push("is_dir = 1".into());
        }
        if self.files_only {
            clauses.push("is_dir = 0".into());
        }
        if let Some(n) = self.min_size {
            clauses.push("size >= ?".into());
            args.push(Value::Integer(n as i64));
        }
        if let Some(n) = self.max_size {
            clauses.push("size <= ?".into());
            args.push(Value::Integer(n as i64));
        }
        if let Some(t) = self.modified_after {
            clauses.push("mtime >= ?".into());
            args.push(Value::Integer(t as i64));
        }
        if let Some(t) = self.modified_before {
            clauses.push("mtime <= ?".into());
            args.push(Value::Integer(t as i64));
        }
        if let Some(c) = &self.category {
            clauses.push("category = ?".into());
            args.push(Value::Text(c.clone()));
        }
        if self.hashed_only {
            clauses.push("hash IS NOT NULL".into());
        }

        let where_clause = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        (where_clause, args)
    }

    fn order_clause(&self) -> String {
        match self.sort {
            Some(s) => format!(
                " ORDER BY {} {}",
                s.column(),
                if self.descending { "DESC" } else { "ASC" }
            ),
            None => String::new(),
        }
    }
}

/// Translate a glob pattern into SQL `LIKE`, which has `%` and `_`.
fn glob_to_like(glob: &str) -> String {
    let mut out = String::with_capacity(glob.len() + 2);
    for c in glob.chars() {
        match c {
            '*' => out.push('%'),
            '?' => out.push('_'),
            // LIKE has no character classes; keep the literal rather than lie.
            '[' | ']' => out.push(c),
            c => out.push(c),
        }
    }
    out
}

/// Run a query and return the matching rows.
pub fn run(db: &Db, q: &Query) -> Result<Vec<IndexEntry>> {
    let (where_clause, args) = q.to_where();
    let sql = format!(
        "SELECT backend, path, name, size, mtime, is_dir, category, hash FROM entries{where_clause}{} LIMIT ? OFFSET ?",
        q.order_clause()
    );
    db.read(|conn| {
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| omni_core::Error::Other(format!("preparing the search: {e}")))?;
        let mut values = args.clone();
        values.push(Value::Integer(q.limit as i64));
        values.push(Value::Integer(q.offset as i64));
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values.iter()), |r| {
                Ok(IndexEntry {
                    backend: r.get(0)?,
                    path: r.get(1)?,
                    name: r.get(2)?,
                    size: r.get::<_, i64>(3)? as u64,
                    mtime: r.get::<_, i64>(4)? as u64,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    category: r.get(6)?,
                    hash: r.get(7)?,
                })
            })
            .map_err(|e| omni_core::Error::Other(format!("running the search: {e}")))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| omni_core::Error::Other(format!("reading a row: {e}")))?);
        }
        Ok(out)
    })
}

/// How many rows a query matches, ignoring paging.
pub fn count(db: &Db, q: &Query) -> Result<u64> {
    let (where_clause, args) = q.to_where();
    let sql = format!("SELECT COUNT(*) FROM entries{where_clause}");
    db.read(|conn: &Connection| {
        let n: i64 = conn
            .query_row(&sql, rusqlite::params_from_iter(args.iter()), |r| r.get(0))
            .map_err(|e| omni_core::Error::Other(format!("counting: {e}")))?;
        Ok(n as u64)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded() -> Db {
        let db = Db::in_memory().unwrap();
        let rows = vec![
            IndexEntry::new("b1", "photos/2024/beach.jpg").with_size(2_000_000).with_mtime(1_700_000_000).with_category("Image"),
            IndexEntry::new("b1", "photos/2023/mountain.jpg").with_size(1_000_000).with_mtime(1_600_000_000).with_category("Image"),
            IndexEntry::new("b1", "videos/holiday.mkv").with_size(9_000_000_000).with_mtime(1_700_000_000).with_category("Video"),
            IndexEntry::new("b2", "backup/beach.jpg").with_size(2_000_000).with_mtime(1_700_000_000).with_category("Image"),
            IndexEntry::new("b2", "docs/report.pdf").with_size(500_000).with_mtime(1_500_000_000).with_category("Document"),
            IndexEntry::new("b1", "photos").dir(),
        ];
        db.upsert_many(&rows).unwrap();
        db
    }

    #[test]
    fn text_search_is_a_case_insensitive_substring() {
        let db = seeded();
        let hits = run(&db, &Query::new().text("BEACH")).unwrap();
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.name.contains("beach")));
    }

    #[test]
    fn glob_search_translates_to_like() {
        let db = seeded();
        let hits = run(&db, &Query::new().text("*.jpg")).unwrap();
        assert_eq!(hits.len(), 3);
        let hits = run(&db, &Query::new().text("beach.??g")).unwrap();
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn backend_filter_narrows_results() {
        let db = seeded();
        let hits = run(&db, &Query::new().text("beach").backend("b2")).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].backend, "b2");
    }

    #[test]
    fn size_and_date_filters() {
        let db = seeded();
        let big = run(&db, &Query::new().files_only().min_size(1_000_000)).unwrap();
        assert!(big.iter().all(|e| e.size >= 1_000_000));
        assert!(big.iter().all(|e| !e.is_dir));

        let recent = run(
            &db,
            &Query::new().files_only().clone_with(|q| q.modified_after = Some(1_650_000_000)),
        )
        .unwrap();
        assert!(recent.iter().all(|e| e.mtime >= 1_650_000_000));
        assert_eq!(recent.len(), 3);
    }

    #[test]
    fn category_filter_works() {
        let db = seeded();
        let mut q = Query::new();
        q.category = Some("Image".into());
        let hits = run(&db, &q).unwrap();
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().all(|h| h.category == "Image"));
    }

    #[test]
    fn sorting_by_size_descending_puts_the_biggest_first() {
        let db = seeded();
        let hits = run(&db, &Query::new().files_only().largest_first()).unwrap();
        assert_eq!(hits[0].size, 9_000_000_000);
        assert!(hits.windows(2).all(|w| w[0].size >= w[1].size));
    }

    #[test]
    fn paging_returns_disjoint_pages() {
        let db = seeded();
        let page1 = run(&db, &Query::new().files_only().limit(2).clone_with(|q| q.offset = 0)).unwrap();
        let page2 = run(&db, &Query::new().files_only().limit(2).clone_with(|q| q.offset = 2)).unwrap();
        assert_eq!(page1.len(), 2);
        assert_eq!(page2.len(), 2);
        let p1: Vec<&str> = page1.iter().map(|e| e.path.as_str()).collect();
        let p2: Vec<&str> = page2.iter().map(|e| e.path.as_str()).collect();
        assert!(p1.iter().all(|p| !p2.contains(p)), "pages overlapped");
    }

    #[test]
    fn count_ignores_paging() {
        let db = seeded();
        assert_eq!(count(&db, &Query::new().files_only()).unwrap(), 5);
        assert_eq!(
            count(&db, &Query::new().files_only().limit(1)).unwrap(),
            5,
            "the limit must not truncate the count"
        );
    }

    #[test]
    fn directories_only_excludes_files() {
        let db = seeded();
        let mut q = Query::new();
        q.directories_only = true;
        let hits = run(&db, &q).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].is_dir);
    }

    #[test]
    fn hashed_only_finds_deduplicable_files() {
        let db = Db::in_memory().unwrap();
        let mut a = IndexEntry::new("b1", "a.txt").with_size(1);
        a.hash = Some("aa".into());
        db.upsert_many(&[a, IndexEntry::new("b1", "b.txt").with_size(1)])
            .unwrap();
        let hits = run(&db, &Query::new().clone_with(|q| q.hashed_only = true)).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "a.txt");
    }

    #[test]
    fn a_quote_in_the_query_cannot_break_the_sql() {
        let db = seeded();
        // Bound parameters mean this is just a search for a literal string.
        let hits = run(&db, &Query::new().text("'; DROP TABLE entries; --")).unwrap();
        assert!(hits.is_empty());
        assert_eq!(db.count(), 6, "the table must still be there");
    }

    #[test]
    fn an_empty_query_returns_everything_up_to_the_limit() {
        let db = seeded();
        let hits = run(&db, &Query::new().limit(100)).unwrap();
        assert_eq!(hits.len(), 6);
    }

    #[test]
    fn glob_to_like_translation() {
        assert_eq!(glob_to_like("*.jpg"), "%.jpg");
        assert_eq!(glob_to_like("a?c"), "a_c");
        assert_eq!(glob_to_like("plain"), "plain");
    }

    /// Test-only copy-with-mutation, so each test can tweak one field.
    impl Query {
        fn clone_with(mut self, f: impl FnOnce(&mut Query)) -> Query {
            f(&mut self);
            self
        }
    }
}
