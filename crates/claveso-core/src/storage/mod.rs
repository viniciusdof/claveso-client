//! Local SQLite persistence (WAL mode) and LRU album cover disk cache.

mod covers;
mod history;
mod metadata;
mod profiles;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;
use tracing::debug;

use crate::CoreError;
use crate::config::ProfileId;

pub(crate) use self::covers::{CoverImage, CoverOwner};
pub(crate) use self::history::PendingHistoryRow;

/// Default total cover cache budget in bytes (200 MiB).
pub(crate) const DEFAULT_MAX_COVER_CACHE_BYTES: u64 = 200 * 1024 * 1024;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS profiles (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    base_url TEXT NOT NULL,
    username TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE IF NOT EXISTS pending_history (
    client_id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL,
    track_id INTEGER NOT NULL,
    kind TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    listened_ms INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_retry_at INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX IF NOT EXISTS idx_pending_history_due
    ON pending_history (profile_id, next_retry_at);

CREATE TABLE IF NOT EXISTS cover_cache (
    profile_id TEXT NOT NULL,
    owner TEXT NOT NULL,
    item_id INTEGER NOT NULL,
    size INTEGER NOT NULL,
    file_name TEXT NOT NULL,
    byte_len INTEGER NOT NULL,
    last_accessed INTEGER NOT NULL,
    etag TEXT,
    PRIMARY KEY (profile_id, owner, item_id, size)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_cover_cache_lru
    ON cover_cache (last_accessed);
";

const CACHE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS metadata_cache (
    profile_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    item_id TEXT NOT NULL,
    payload TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (profile_id, kind, item_id)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_metadata_cache_age
    ON metadata_cache (updated_at);
";

/// Thread-safe SQLite store and on-disk cover cache.
pub struct LocalStore {
    conn: Mutex<Connection>,
    metadata: Mutex<Connection>,
    cache_dir: PathBuf,
    max_cover_cache_bytes: u64,
}

impl std::fmt::Debug for LocalStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalStore")
            .field("cache_dir", &self.cache_dir)
            .field("max_cover_cache_bytes", &self.max_cover_cache_bytes)
            .finish_non_exhaustive()
    }
}

impl LocalStore {
    /// Opens or creates the persistence database under `data_dir` and the metadata cache under `cache_dir`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if the directory or SQLite database cannot be initialized.
    pub fn open(data_dir: &Path, cache_dir: &Path) -> Result<Self, CoreError> {
        fs::create_dir_all(data_dir).map_err(storage_err)?;
        fs::create_dir_all(cache_dir).map_err(storage_err)?;
        let db_path = data_dir.join("claveso.db");
        let conn = Connection::open(&db_path).map_err(storage_err)?;
        let metadata = Connection::open(cache_dir.join("metadata.db")).map_err(storage_err)?;
        Self::init(
            conn,
            metadata,
            cache_dir.to_path_buf(),
            DEFAULT_MAX_COVER_CACHE_BYTES,
        )
    }

    /// Opens an isolated in-memory SQLite store for tests.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if SQLite initialization fails.
    pub fn open_in_memory(cache_dir: &Path) -> Result<Self, CoreError> {
        fs::create_dir_all(cache_dir).map_err(storage_err)?;
        let conn = Connection::open_in_memory().map_err(storage_err)?;
        let metadata = Connection::open_in_memory().map_err(storage_err)?;
        Self::init(
            conn,
            metadata,
            cache_dir.to_path_buf(),
            DEFAULT_MAX_COVER_CACHE_BYTES,
        )
    }

    fn init(
        conn: Connection,
        metadata: Connection,
        cache_dir: PathBuf,
        max_cover_cache_bytes: u64,
    ) -> Result<Self, CoreError> {
        for db in [&conn, &metadata] {
            db.pragma_update(None, "journal_mode", "WAL")
                .map_err(storage_err)?;
            db.pragma_update(None, "synchronous", "NORMAL")
                .map_err(storage_err)?;
            db.pragma_update(None, "foreign_keys", "ON")
                .map_err(storage_err)?;
            db.pragma_update(None, "busy_timeout", 5_000)
                .map_err(storage_err)?;
        }
        let legacy_cache: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('cover_cache') WHERE name = 'album_id')",
                [],
                |row| row.get(0),
            )
            .map_err(storage_err)?;
        if legacy_cache {
            conn.execute_batch("DROP TABLE cover_cache;")
                .map_err(storage_err)?;
            match fs::remove_dir_all(cache_dir.join("covers")) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    return Err(storage_err(err));
                }
                _ => {}
            }
        }
        conn.execute_batch(SCHEMA).map_err(storage_err)?;
        metadata.execute_batch(CACHE_SCHEMA).map_err(storage_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
            metadata: Mutex::new(metadata),
            cache_dir,
            max_cover_cache_bytes,
        })
    }

    /// Sets the total on-disk cover cache budget in bytes; call [`Self::enforce_cover_budget`] to apply it.
    pub const fn set_max_cover_cache_bytes(&mut self, max_bytes: u64) {
        self.max_cover_cache_bytes = max_bytes;
    }

    /// Returns the cover cache budget in bytes.
    #[must_use]
    pub const fn max_cover_cache_bytes(&self) -> u64 {
        self.max_cover_cache_bytes
    }

    /// Returns the bytes used by cached covers, the part the cache budget limits.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database failure.
    pub fn cache_used_bytes(&self) -> Result<u64, CoreError> {
        let conn = self.lock()?;
        let used: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(byte_len), 0) FROM cover_cache",
                [],
                |row| row.get(0),
            )
            .map_err(storage_err)?;
        Ok(u64::try_from(used).unwrap_or(0))
    }

    /// Deletes every cached cover and metadata entry; profiles, tokens, and pending history stay.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database or file system failure.
    pub fn clear_cache(&self) -> Result<(), CoreError> {
        {
            let mut metadata = self.metadata_lock()?;
            let tx = metadata.transaction().map_err(storage_err)?;
            tx.execute("DELETE FROM metadata_cache", [])
                .map_err(storage_err)?;
            tx.commit().map_err(storage_err)?;
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute("DELETE FROM cover_cache", [])
            .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        drop(conn);
        match fs::remove_dir_all(self.cache_dir.join("covers")) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(storage_err(err)),
            _ => Ok(()),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, CoreError> {
        self.conn
            .lock()
            .map_err(|_| CoreError::Storage("storage lock poisoned".to_owned()))
    }

    fn metadata_lock(&self) -> Result<MutexGuard<'_, Connection>, CoreError> {
        self.metadata
            .lock()
            .map_err(|_| CoreError::Storage("metadata cache lock poisoned".to_owned()))
    }

    fn profile_cover_dir(&self, profile_id: &ProfileId) -> PathBuf {
        self.cache_dir.join("covers").join(profile_id.as_str())
    }
}

fn storage_err(err: impl std::fmt::Display) -> CoreError {
    CoreError::Storage(err.to_string())
}

fn remove_evicted(paths: Vec<PathBuf>) {
    for path in paths {
        debug!(?path, "evicting cached album cover");
        let _ = fs::remove_file(path);
    }
}
