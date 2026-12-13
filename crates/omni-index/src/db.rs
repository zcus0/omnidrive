//! The index database: schema, migrations and batched upserts.
//!
//! One connection for writes (SQLite allows exactly one at a time) and WAL mode
//! so a search during a scan does not block or get blocked.

use omni_core::{Error, Result};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

/// The schema version this build understands.
pub const VERSION: i32 = 1;

/// One indexed file or directory.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexEntry {
    pub backend: String,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub mtime: u64,
    pub is_dir: bool,
    pub category: String,
    pub hash: Option<String>,
}

impl IndexEntry {
    pub fn new(backend: &str, path: &str) -> Self {
        Self {
            backend: backend.to_string(),
            path: path.to_string(),
            name: omni_vfs::leaf(path).to_string(),
            size: 0,
            mtime: 0,
            is_dir: false,
            category: String::new(),
            hash: None,
        }
    }

    pub fn with_size(mut self, size: u64) -> Self {
        self.size = size;
        self
    }

    pub fn dir(mut self) -> Self {
        self.is_dir = true;
        self
    }

    pub fn with_mtime(mut self, mtime: u64) -> Self {
        self.mtime = mtime;
        self
    }

    pub fn with_category(mut self, c: &str) -> Self {
        self.category = c.to_string();
        self
    }
}

/// The index.
pub struct Db {
    path: PathBuf,
    writer: Mutex<Connection>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db").field("path", &self.path).finish()
    }
}

impl Db {
    pub fn default_path() -> PathBuf {
        omni_core::paths::sub("index.sqlite")
    }

    /// Open (or create) the index at `path`.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)
            .map_err(|e| Error::Other(format!("opening the index: {e}")))?;
        Self::configure(&conn)?;
        let db = Self {
            path,
            writer: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    /// An in-memory index, for tests and for a preview mode.
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|e| Error::Other(format!("opening a memory index: {e}")))?;
        let db = Self {
            path: PathBuf::from(":memory:"),
            writer: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn configure(conn: &Connection) -> Result<()> {
        // WAL: readers never block the writer, which is what makes search usable
        // during a scan.
        conn.pragma_update(None, "journal_mode", "WAL").ok();
        conn.pragma_update(None, "synchronous", "NORMAL").ok();
        conn.busy_timeout(std::time::Duration::from_secs(10)).ok();
        Ok(())
    }

    /// Create or upgrade the schema.
    pub fn migrate(&self) -> Result<()> {
        let conn = self.writer.lock();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS entries (
                backend   TEXT NOT NULL,
                path      TEXT NOT NULL,
                name      TEXT NOT NULL,
                size      INTEGER NOT NULL DEFAULT 0,
                mtime     INTEGER NOT NULL DEFAULT 0,
                is_dir    INTEGER NOT NULL DEFAULT 0,
                category  TEXT NOT NULL DEFAULT '',
                hash      TEXT,
                indexed_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (backend, path)
            );
            CREATE INDEX IF NOT EXISTS entries_size  ON entries(size);
            CREATE INDEX IF NOT EXISTS entries_mtime ON entries(mtime);
            CREATE INDEX IF NOT EXISTS entries_name  ON entries(name);
            CREATE INDEX IF NOT EXISTS entries_hash  ON entries(hash);
            CREATE INDEX IF NOT EXISTS entries_cat   ON entries(category);
            CREATE TABLE IF NOT EXISTS roots (
                backend   TEXT NOT NULL,
                path      TEXT NOT NULL,
                scanned_at INTEGER NOT NULL DEFAULT 0,
                files     INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (backend, path)
            );
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            "#,
        )
        .map_err(|e| Error::Other(format!("creating the index schema: {e}")))?;
        let current: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);
        if current != VERSION {
            conn.pragma_update(None, "user_version", VERSION)
                .map_err(|e| Error::Other(format!("setting the schema version: {e}")))?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> i32 {
        self.writer
            .lock()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// Insert or update many entries in one transaction.
    ///
    /// A batch is all-or-nothing so a cancelled scan cannot leave the index
    /// half-updated for a folder it claimed to have finished.
    pub fn upsert_many(&self, entries: &[IndexEntry]) -> Result<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut conn = self.writer.lock();
        let tx = conn
            .transaction()
            .map_err(|e| Error::Other(format!("starting a transaction: {e}")))?;
        let now = omni_core::paths::now_unix() as i64;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO entries (backend, path, name, size, mtime, is_dir, category, hash, indexed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(backend, path) DO UPDATE SET
                        name=excluded.name, size=excluded.size, mtime=excluded.mtime,
                        is_dir=excluded.is_dir, category=excluded.category,
                        hash=COALESCE(excluded.hash, entries.hash),
                        indexed_at=excluded.indexed_at",
                )
                .map_err(|e| Error::Other(format!("preparing the upsert: {e}")))?;
            for row in entries {
                stmt.execute(params![
                    row.backend,
                    row.path,
                    row.name,
                    row.size as i64,
                    row.mtime as i64,
                    row.is_dir as i64,
                    row.category,
                    row.hash,
                    now
                ])
                .map_err(|err| {
                    Error::Other(format!("indexing '{}': {err}", row.path))
                })?;
            }
        }
        tx.commit()
            .map_err(|e| Error::Other(format!("committing the batch: {e}")))?;
        Ok(entries.len())
    }

    /// Record that a root was scanned.
    pub fn mark_root(&self, backend: &str, path: &str, files: u64) -> Result<()> {
        let conn = self.writer.lock();
        conn.execute(
            "INSERT INTO roots (backend, path, scanned_at, files) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(backend, path) DO UPDATE SET scanned_at=excluded.scanned_at, files=excluded.files",
            params![backend, path, omni_core::paths::now_unix() as i64, files as i64],
        )
        .map_err(|e| Error::Other(format!("recording the scan: {e}")))?;
        Ok(())
    }

    /// When a root was last scanned, and how many files it had.
    pub fn root_info(&self, backend: &str, path: &str) -> Option<(u64, u64)> {
        let conn = self.writer.lock();
        conn.query_row(
            "SELECT scanned_at, files FROM roots WHERE backend=?1 AND path=?2",
            params![backend, path],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )
        .optional()
        .ok()
        .flatten()
    }

    /// Delete every entry under a root, before a fresh scan of it.
    pub fn clear_root(&self, backend: &str, path: &str) -> Result<usize> {
        let conn = self.writer.lock();
        let like = if path.is_empty() {
            "%".to_string()
        } else {
            format!("{path}/%")
        };
        let n = conn
            .execute(
                "DELETE FROM entries WHERE backend=?1 AND (path=?2 OR path LIKE ?3)",
                params![backend, path, like],
            )
            .map_err(|e| Error::Other(format!("clearing a root: {e}")))?;
        Ok(n)
    }

    pub fn delete_backend(&self, backend: &str) -> Result<usize> {
        let conn = self.writer.lock();
        let n = conn
            .execute("DELETE FROM entries WHERE backend=?1", params![backend])
            .map_err(|e| Error::Other(format!("removing a backend from the index: {e}")))?;
        conn.execute("DELETE FROM roots WHERE backend=?1", params![backend]).ok();
        Ok(n)
    }

    /// Total rows. Cheap enough for a status bar.
    pub fn count(&self) -> u64 {
        self.writer
            .lock()
            .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as u64
    }

    /// Run a read query on a fresh connection, so it never waits on the writer.
    pub fn read<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        if self.path == Path::new(":memory:") {
            // An in-memory database only exists on its one connection.
            return f(&self.writer.lock());
        }
        let conn = Connection::open(&self.path)
            .map_err(|e| Error::Other(format!("opening a reader: {e}")))?;
        conn.busy_timeout(std::time::Duration::from_secs(10)).ok();
        f(&conn)
    }

    pub fn upsert_root_entries(&self, backend: &str, root: &str, entries: &[IndexEntry]) -> Result<usize> {
        let n = self.upsert_many(entries)?;
        self.mark_root(backend, root, entries.len() as u64)?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, size: u64) -> IndexEntry {
        IndexEntry::new("b1", path).with_size(size)
    }

    #[test]
    fn schema_is_created_and_versioned() {
        let db = Db::in_memory().unwrap();
        assert_eq!(db.schema_version(), VERSION);
        assert_eq!(db.count(), 0);
    }

    #[test]
    fn upsert_is_idempotent_and_updates() {
        let db = Db::in_memory().unwrap();
        db.upsert_many(&[entry("a.txt", 10)]).unwrap();
        assert_eq!(db.count(), 1);
        // Same path again with a new size must update, not duplicate.
        db.upsert_many(&[entry("a.txt", 20)]).unwrap();
        assert_eq!(db.count(), 1);
        let size = db
            .read(|c| {
                Ok(c.query_row("SELECT size FROM entries WHERE path='a.txt'", [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap() as u64)
            })
            .unwrap();
        assert_eq!(size, 20);
    }

    #[test]
    fn a_hash_survives_an_upsert_that_omits_it() {
        let db = Db::in_memory().unwrap();
        let mut e = entry("a.txt", 10);
        e.hash = Some("deadbeef".into());
        db.upsert_many(&[e]).unwrap();
        // A later metadata-only upsert must not wipe the hash we paid to compute.
        db.upsert_many(&[entry("a.txt", 10)]).unwrap();
        let hash: Option<String> = db
            .read(|c| {
                Ok(c.query_row("SELECT hash FROM entries WHERE path='a.txt'", [], |r| r.get(0))
                    .unwrap())
            })
            .unwrap();
        assert_eq!(hash.as_deref(), Some("deadbeef"));
    }

    #[test]
    fn a_large_batch_is_fast_enough() {
        let db = Db::in_memory().unwrap();
        let entries: Vec<IndexEntry> = (0..50_000)
            .map(|i| entry(&format!("dir{}/file{i}.bin", i % 100), i as u64))
            .collect();
        let started = std::time::Instant::now();
        let n = db.upsert_many(&entries).unwrap();
        let elapsed = started.elapsed();
        assert_eq!(n, 50_000);
        assert_eq!(db.count(), 50_000);
        // Not a hard performance assertion, but a canary: this should be well
        // under a second even on a slow machine.
        assert!(
            elapsed.as_secs() < 10,
            "50k inserts took {elapsed:?}"
        );
    }

    #[test]
    fn roots_are_recorded_and_cleared() {
        let db = Db::in_memory().unwrap();
        db.upsert_many(&[entry("photos/a.jpg", 1), entry("photos/b.jpg", 2)]).unwrap();
        db.mark_root("b1", "photos", 2).unwrap();
        let (at, files) = db.root_info("b1", "photos").unwrap();
        assert!(at > 0);
        assert_eq!(files, 2);

        let cleared = db.clear_root("b1", "photos").unwrap();
        assert_eq!(cleared, 2);
        assert_eq!(db.count(), 0);
    }

    #[test]
    fn clear_root_only_touches_its_own_prefix() {
        let db = Db::in_memory().unwrap();
        db.upsert_many(&[
            entry("photos/a.jpg", 1),
            entry("photos2/b.jpg", 2),
        ])
        .unwrap();
        db.clear_root("b1", "photos").unwrap();
        assert_eq!(db.count(), 1);
        assert!(db.read_has("photos2/b.jpg"));
    }

    #[test]
    fn deleting_a_backend_removes_its_rows_and_root() {
        let db = Db::in_memory().unwrap();
        db.upsert_many(&[
            IndexEntry::new("b1", "a").with_size(1),
            IndexEntry::new("b2", "b").with_size(1),
        ])
        .unwrap();
        db.mark_root("b1", "", 1).unwrap();
        let n = db.delete_backend("b1").unwrap();
        assert_eq!(n, 1);
        assert_eq!(db.count(), 1);
        assert!(db.root_info("b1", "").is_none());
    }

    #[test]
    fn an_empty_batch_is_a_no_op() {
        let db = Db::in_memory().unwrap();
        assert_eq!(db.upsert_many(&[]).unwrap(), 0);
    }

    #[test]
    fn a_file_backed_index_reopens_with_its_rows() {
        let dir = std::env::temp_dir().join(format!("omni-idxdb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("index.sqlite");
        {
            let db = Db::open(&path).unwrap();
            db.upsert_many(&[entry("a.txt", 5)]).unwrap();
            assert_eq!(db.count(), 1);
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn readers_can_query_while_the_writer_is_open() {
        let dir = std::env::temp_dir().join(format!("omni-idxrw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = Db::open(dir.join("index.sqlite")).unwrap();
        db.upsert_many(&[entry("a.txt", 5)]).unwrap();
        // A separate connection sees the committed row.
        let n = db
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0)).unwrap()))
            .unwrap();
        assert_eq!(n, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    // Small helper so tests can assert a row exists without repeating SQL.
    impl Db {
        fn read_has(&self, path: &str) -> bool {
            self.read(|c| {
                Ok(c.query_row("SELECT COUNT(*) FROM entries WHERE path=?1", [path], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap()
                    > 0)
            })
            .unwrap_or(false)
        }
    }
}
