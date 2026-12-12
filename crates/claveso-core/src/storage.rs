//! Local SQLite persistence (WAL mode) and LRU album cover disk cache.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use claveso_sdk::protocol::{HistoryKind, Id, NewHistoryEntry};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::debug;

use crate::CoreError;
use crate::config::{ProfileId, ServerProfile};
use crate::history::retry_backoff_ms;

/// Maximum delivery attempts before an outbox history row is dropped.
pub const MAX_HISTORY_ATTEMPTS: u32 = 20;

/// Maximum size of a single cached cover image in bytes (10 MiB).
pub const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;

/// Default total cover cache budget in bytes (200 MiB).
pub const DEFAULT_MAX_COVER_CACHE_BYTES: u64 = 200 * 1024 * 1024;

/// Maximum serialized metadata payload stored in SQLite (2 MiB).
pub const MAX_METADATA_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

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

CREATE TABLE IF NOT EXISTS cover_cache (
    profile_id TEXT NOT NULL,
    album_id INTEGER NOT NULL,
    size INTEGER NOT NULL,
    file_name TEXT NOT NULL,
    byte_len INTEGER NOT NULL,
    last_accessed INTEGER NOT NULL,
    PRIMARY KEY (profile_id, album_id, size)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_cover_cache_lru
    ON cover_cache (last_accessed);
";

/// Queued listening history row awaiting delivery to `claveso-server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingHistoryRow {
    /// Idempotent history payload to send.
    pub entry: NewHistoryEntry,
    /// Number of failed delivery attempts so far.
    pub attempts: u32,
}

/// Thread-safe SQLite store and on-disk cover cache.
pub struct LocalStore {
    conn: Mutex<Connection>,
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
    /// Opens or creates `claveso.db` in WAL mode under `data_dir`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if the directory or SQLite database cannot be initialized.
    pub fn open(data_dir: &Path, cache_dir: &Path) -> Result<Self, CoreError> {
        fs::create_dir_all(data_dir).map_err(storage_err)?;
        fs::create_dir_all(cache_dir).map_err(storage_err)?;
        let db_path = data_dir.join("claveso.db");
        let conn = Connection::open(&db_path).map_err(storage_err)?;
        Self::init(conn, cache_dir.to_path_buf(), DEFAULT_MAX_COVER_CACHE_BYTES)
    }

    /// Opens an isolated in-memory SQLite store for tests.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if SQLite initialization fails.
    pub fn open_in_memory(cache_dir: &Path) -> Result<Self, CoreError> {
        fs::create_dir_all(cache_dir).map_err(storage_err)?;
        let conn = Connection::open_in_memory().map_err(storage_err)?;
        Self::init(conn, cache_dir.to_path_buf(), DEFAULT_MAX_COVER_CACHE_BYTES)
    }

    fn init(
        conn: Connection,
        cache_dir: PathBuf,
        max_cover_cache_bytes: u64,
    ) -> Result<Self, CoreError> {
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(storage_err)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(storage_err)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(storage_err)?;
        conn.pragma_update(None, "busy_timeout", 5_000)
            .map_err(storage_err)?;
        conn.execute_batch(SCHEMA).map_err(storage_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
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
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute("DELETE FROM cover_cache", [])
            .map_err(storage_err)?;
        tx.execute("DELETE FROM metadata_cache", [])
            .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        drop(conn);
        match fs::remove_dir_all(self.cache_dir.join("covers")) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(storage_err(err)),
            _ => Ok(()),
        }
    }

    /// Keeps only the `max_rows` most recently written metadata entries.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database failure.
    pub fn trim_metadata(&self, max_rows: u32) -> Result<(), CoreError> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM metadata_cache WHERE rowid IN (
                SELECT rowid FROM metadata_cache ORDER BY updated_at DESC LIMIT -1 OFFSET ?1
            )",
            params![max_rows],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, CoreError> {
        self.conn
            .lock()
            .map_err(|_| CoreError::Storage("storage lock poisoned".to_owned()))
    }

    /// Lists all configured profiles along with the active profile id if set.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on query failure.
    pub fn list_profiles(&self) -> Result<(Vec<ServerProfile>, Option<ProfileId>), CoreError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT id, label, base_url, username, active FROM profiles ORDER BY id")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .map_err(storage_err)?;

        let mut profiles = Vec::new();
        let mut active_id = None;
        for row in rows {
            let (raw_id, label, base_url, username, active) = row.map_err(storage_err)?;
            let id = ProfileId::new(raw_id)?;
            if active != 0 {
                active_id = Some(id.clone());
            }
            profiles.push(ServerProfile {
                id,
                label,
                base_url,
                username,
            });
        }
        Ok((profiles, active_id))
    }

    /// Inserts or updates a server profile and optionally marks it active.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn upsert_profile(
        &self,
        profile: &ServerProfile,
        set_active: bool,
    ) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        if set_active {
            tx.execute("UPDATE profiles SET active = 0", [])
                .map_err(storage_err)?;
        }
        tx.execute(
            "INSERT INTO profiles (id, label, base_url, username, active)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                base_url = excluded.base_url,
                username = excluded.username,
                active = CASE WHEN ?5 = 1 THEN 1 ELSE profiles.active END",
            params![
                profile.id.as_str(),
                profile.label,
                profile.base_url,
                profile.username,
                i64::from(set_active),
            ],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Marks `profile_id` as the active profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn set_active_profile(&self, profile_id: &ProfileId) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute("UPDATE profiles SET active = 0", [])
            .map_err(storage_err)?;
        tx.execute(
            "UPDATE profiles SET active = 1 WHERE id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Deletes a profile and its cached metadata, covers, and pending history rows.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn remove_profile(&self, profile_id: &ProfileId) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute(
            "DELETE FROM profiles WHERE id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.execute(
            "DELETE FROM pending_history WHERE profile_id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.execute(
            "DELETE FROM metadata_cache WHERE profile_id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.execute(
            "DELETE FROM cover_cache WHERE profile_id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;

        let profile_covers = self.profile_cover_dir(profile_id);
        if profile_covers.exists() {
            let _ = fs::remove_dir_all(profile_covers);
        }
        Ok(())
    }

    /// Persists a listening history entry in the durable outbox.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn enqueue_history(
        &self,
        profile_id: &ProfileId,
        entry: &NewHistoryEntry,
    ) -> Result<(), CoreError> {
        let conn = self.lock()?;
        let listened_ms = i64::try_from(entry.listened_ms).unwrap_or(i64::MAX);
        conn.execute(
            "INSERT OR IGNORE INTO pending_history
                (client_id, profile_id, track_id, kind, started_at, listened_ms, attempts, next_retry_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0)",
            params![
                entry.client_id,
                profile_id.as_str(),
                entry.track_id.get(),
                history_kind_str(entry.kind),
                entry.started_at,
                listened_ms,
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    /// Fetches up to `limit` due history rows for `profile_id` (ignoring backoff when `include_backoff`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on query failure.
    pub fn due_history_batch(
        &self,
        profile_id: &ProfileId,
        now_ms: i64,
        limit: usize,
        include_backoff: bool,
    ) -> Result<Vec<PendingHistoryRow>, CoreError> {
        let conn = self.lock()?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let cutoff = if include_backoff { i64::MAX } else { now_ms };
        let mut stmt = conn
            .prepare(
                "SELECT client_id, track_id, kind, started_at, listened_ms, attempts
                 FROM pending_history
                 WHERE profile_id = ?1 AND next_retry_at <= ?2
                 ORDER BY started_at ASC
                 LIMIT ?3",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![profile_id.as_str(), cutoff, limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(storage_err)?;

        let mut out = Vec::new();
        for row in rows {
            let (client_id, track_id, kind, started_at, listened_ms, attempts) =
                row.map_err(storage_err)?;
            out.push(PendingHistoryRow {
                entry: NewHistoryEntry {
                    client_id,
                    track_id: Id::from(track_id),
                    kind: parse_history_kind(&kind),
                    started_at,
                    listened_ms: u64::try_from(listened_ms).unwrap_or(0),
                },
                attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
            });
        }
        Ok(out)
    }

    /// Removes acknowledged history entries from the outbox.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn delete_history(&self, client_ids: &[String]) -> Result<(), CoreError> {
        if client_ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        for client_id in client_ids {
            tx.execute(
                "DELETE FROM pending_history WHERE client_id = ?1",
                params![client_id],
            )
            .map_err(storage_err)?;
        }
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Marks a batch of history entries for retry with jittered exponential backoff.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn record_history_failure(
        &self,
        rows: &[PendingHistoryRow],
        now_ms: i64,
    ) -> Result<(), CoreError> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        for (idx, row) in rows.iter().enumerate() {
            let next_attempts = row.attempts.saturating_add(1);
            if next_attempts >= MAX_HISTORY_ATTEMPTS {
                tx.execute(
                    "DELETE FROM pending_history WHERE client_id = ?1",
                    params![row.entry.client_id],
                )
                .map_err(storage_err)?;
                continue;
            }
            let seed = u64::try_from(now_ms.max(0))
                .unwrap_or(0)
                .wrapping_add(idx as u64);
            let next_retry_at = now_ms.saturating_add(retry_backoff_ms(next_attempts, seed));
            tx.execute(
                "UPDATE pending_history
                 SET attempts = ?2, next_retry_at = ?3
                 WHERE client_id = ?1",
                params![row.entry.client_id, i64::from(next_attempts), next_retry_at],
            )
            .map_err(storage_err)?;
        }
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Counts queued history entries for `profile_id` (or across all profiles when `None`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on query failure.
    pub fn pending_history_count(
        &self,
        profile_id: Option<&ProfileId>,
    ) -> Result<usize, CoreError> {
        let conn = self.lock()?;
        let count: i64 = match profile_id {
            Some(id) => conn
                .query_row(
                    "SELECT COUNT(*) FROM pending_history WHERE profile_id = ?1",
                    params![id.as_str()],
                    |row| row.get(0),
                )
                .map_err(storage_err)?,
            None => conn
                .query_row("SELECT COUNT(*) FROM pending_history", [], |row| row.get(0))
                .map_err(storage_err)?,
        };
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Stores a JSON metadata entry in the local cache, enforcing payload size limits.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on serialization, size cap, or write failure.
    pub fn put_metadata<T: Serialize>(
        &self,
        profile_id: &ProfileId,
        kind: &str,
        item_id: &str,
        value: &T,
        now_ms: i64,
    ) -> Result<(), CoreError> {
        let payload = serde_json::to_string(value).map_err(storage_err)?;
        if payload.len() > MAX_METADATA_PAYLOAD_BYTES {
            return Err(CoreError::Storage(
                "metadata cache entry exceeds size limit".to_owned(),
            ));
        }
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO metadata_cache (profile_id, kind, item_id, payload, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(profile_id, kind, item_id) DO UPDATE SET
                payload = excluded.payload,
                updated_at = excluded.updated_at",
            params![profile_id.as_str(), kind, item_id, payload, now_ms],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    /// Loads a cached JSON metadata entry if present and valid.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database query failure.
    pub fn get_metadata<T: DeserializeOwned>(
        &self,
        profile_id: &ProfileId,
        kind: &str,
        item_id: &str,
    ) -> Result<Option<T>, CoreError> {
        let conn = self.lock()?;
        let payload: Option<String> = conn
            .query_row(
                "SELECT payload FROM metadata_cache
                 WHERE profile_id = ?1 AND kind = ?2 AND item_id = ?3",
                params![profile_id.as_str(), kind, item_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;
        let Some(payload) = payload else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&payload).ok())
    }

    /// Looks up a cached album cover on disk and refreshes its LRU timestamp.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database failure.
    pub fn get_cover(
        &self,
        profile_id: &ProfileId,
        album_id: Id,
        size: Option<u32>,
        now_ms: i64,
    ) -> Result<Option<PathBuf>, CoreError> {
        let size_key = i64::from(size.unwrap_or(0));
        let conn = self.lock()?;
        let file_name: Option<String> = conn
            .query_row(
                "SELECT file_name FROM cover_cache
                 WHERE profile_id = ?1 AND album_id = ?2 AND size = ?3",
                params![profile_id.as_str(), album_id.get(), size_key],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;
        let Some(file_name) = file_name else {
            return Ok(None);
        };
        let path = self.profile_cover_dir(profile_id).join(&file_name);
        if !path.is_file() {
            let _ = conn.execute(
                "DELETE FROM cover_cache WHERE profile_id = ?1 AND album_id = ?2 AND size = ?3",
                params![profile_id.as_str(), album_id.get(), size_key],
            );
            return Ok(None);
        }
        let _ = conn.execute(
            "UPDATE cover_cache SET last_accessed = ?4
             WHERE profile_id = ?1 AND album_id = ?2 AND size = ?3",
            params![profile_id.as_str(), album_id.get(), size_key, now_ms],
        );
        Ok(Some(path))
    }

    /// Writes an album cover atomically to disk and evicts least-recently-used covers if over budget.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if `bytes` exceeds [`MAX_COVER_BYTES`] or I/O fails.
    pub fn put_cover(
        &self,
        profile_id: &ProfileId,
        album_id: Id,
        size: Option<u32>,
        content_type: &str,
        bytes: &[u8],
        now_ms: i64,
    ) -> Result<PathBuf, CoreError> {
        if bytes.len() > MAX_COVER_BYTES {
            return Err(CoreError::Storage(
                "cover payload exceeds size limit".to_owned(),
            ));
        }
        let dir = self.profile_cover_dir(profile_id);
        fs::create_dir_all(&dir).map_err(storage_err)?;
        let size_key = size.unwrap_or(0);
        let ext = cover_extension(content_type);
        let file_name = format!("{}_{size_key}.{ext}", album_id.get());
        let final_path = dir.join(&file_name);
        crate::file::write_atomic(&final_path, bytes)?;

        let byte_len = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        let previous_file: Option<String> = tx
            .query_row(
                "SELECT file_name FROM cover_cache
                 WHERE profile_id = ?1 AND album_id = ?2 AND size = ?3",
                params![profile_id.as_str(), album_id.get(), i64::from(size_key)],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;
        tx.execute(
            "INSERT INTO cover_cache (profile_id, album_id, size, file_name, byte_len, last_accessed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(profile_id, album_id, size) DO UPDATE SET
                file_name = excluded.file_name,
                byte_len = excluded.byte_len,
                last_accessed = excluded.last_accessed",
            params![
                profile_id.as_str(),
                album_id.get(),
                i64::from(size_key),
                file_name,
                byte_len,
                now_ms,
            ],
        )
        .map_err(storage_err)?;

        let mut evicted_paths = Vec::new();
        if let Some(old_name) = previous_file
            && old_name != file_name
        {
            evicted_paths.push(dir.join(old_name));
        }
        self.evict_excess_covers(
            &tx,
            Some((profile_id, album_id, size_key)),
            &mut evicted_paths,
        )?;
        tx.commit().map_err(storage_err)?;
        drop(conn);

        remove_evicted(evicted_paths);
        Ok(final_path)
    }

    /// Evicts least-recently-used covers until the cache fits the current budget.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if the cover index cannot be read or updated.
    pub fn enforce_cover_budget(&self) -> Result<(), CoreError> {
        let mut evicted_paths = Vec::new();
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        self.evict_excess_covers(&tx, None, &mut evicted_paths)?;
        tx.commit().map_err(storage_err)?;
        drop(conn);
        remove_evicted(evicted_paths);
        Ok(())
    }

    fn evict_excess_covers(
        &self,
        tx: &rusqlite::Transaction<'_>,
        keep: Option<(&ProfileId, Id, u32)>,
        evicted_paths: &mut Vec<PathBuf>,
    ) -> Result<(), CoreError> {
        let total: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(byte_len), 0) FROM cover_cache",
                [],
                |row| row.get(0),
            )
            .map_err(storage_err)?;
        let mut total = u64::try_from(total).unwrap_or(0);
        if total <= self.max_cover_cache_bytes {
            return Ok(());
        }

        let mut stmt = tx
            .prepare(
                "SELECT profile_id, album_id, size, file_name, byte_len
                 FROM cover_cache
                 ORDER BY last_accessed ASC",
            )
            .map_err(storage_err)?;
        let candidates: Vec<(String, i64, i64, String, u64)> = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                ))
            })
            .map_err(storage_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_err)?;
        drop(stmt);

        for (evict_profile, evict_album, evict_size, evict_file, len) in candidates {
            if total <= self.max_cover_cache_bytes {
                break;
            }
            if keep.is_some_and(|(profile, album, size)| {
                evict_profile == profile.as_str()
                    && evict_album == album.get()
                    && evict_size == i64::from(size)
            }) {
                continue;
            }
            tx.execute(
                "DELETE FROM cover_cache
                 WHERE profile_id = ?1 AND album_id = ?2 AND size = ?3",
                params![evict_profile, evict_album, evict_size],
            )
            .map_err(storage_err)?;
            total = total.saturating_sub(len);
            evicted_paths.push(
                self.cache_dir
                    .join("covers")
                    .join(evict_profile)
                    .join(evict_file),
            );
        }
        Ok(())
    }

    fn profile_cover_dir(&self, profile_id: &ProfileId) -> PathBuf {
        self.cache_dir.join("covers").join(profile_id.as_str())
    }
}

fn remove_evicted(paths: Vec<PathBuf>) {
    for path in paths {
        debug!(?path, "evicting cached album cover");
        let _ = fs::remove_file(path);
    }
}

fn storage_err(err: impl std::fmt::Display) -> CoreError {
    CoreError::Storage(err.to_string())
}

const fn history_kind_str(kind: HistoryKind) -> &'static str {
    match kind {
        HistoryKind::Play => "play",
        HistoryKind::Skip => "skip",
    }
}

fn parse_history_kind(raw: &str) -> HistoryKind {
    match raw {
        "skip" => HistoryKind::Skip,
        _ => HistoryKind::Play,
    }
}

fn cover_extension(content_type: &str) -> &'static str {
    if content_type.contains("png") {
        "png"
    } else if content_type.contains("webp") {
        "webp"
    } else {
        "jpg"
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::testing::temp_root;

    #[test]
    fn profiles_and_history_outbox_roundtrip() -> Result<(), CoreError> {
        let dir = temp_root("store-test");
        let store = LocalStore::open_in_memory(&dir)?;
        let prod = ProfileId::new("prod")?;
        let profile = ServerProfile {
            id: prod.clone(),
            label: "Home".to_owned(),
            base_url: "https://music.example.com".to_owned(),
            username: "alice".to_owned(),
        };
        store.upsert_profile(&profile, true)?;

        let (profiles, active) = store.list_profiles()?;
        assert_eq!(profiles, vec![profile]);
        assert_eq!(active, Some(prod.clone()));

        let entry = NewHistoryEntry {
            client_id: Uuid::new_v4().to_string(),
            track_id: Id::from(42),
            kind: HistoryKind::Play,
            started_at: 10_000,
            listened_ms: 95_000,
        };
        store.enqueue_history(&prod, &entry)?;
        store.enqueue_history(&prod, &entry)?;
        assert_eq!(store.pending_history_count(Some(&prod))?, 1);

        let due = store.due_history_batch(&prod, 20_000, 10, false)?;
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].entry, entry);

        store.record_history_failure(&due, 20_000)?;
        assert_eq!(
            store.due_history_batch(&prod, 20_500, 10, false)?,
            Vec::new()
        );
        assert_eq!(store.due_history_batch(&prod, 20_500, 10, true)?.len(), 1);
        assert_eq!(store.due_history_batch(&prod, 100_000, 10, false)?.len(), 1);

        store.delete_history(std::slice::from_ref(&entry.client_id))?;
        assert_eq!(store.pending_history_count(Some(&prod))?, 0);

        let doomed = NewHistoryEntry {
            client_id: Uuid::new_v4().to_string(),
            track_id: Id::from(43),
            kind: HistoryKind::Play,
            started_at: 30_000,
            listened_ms: 95_000,
        };
        store.enqueue_history(&prod, &doomed)?;
        for step in 0..MAX_HISTORY_ATTEMPTS {
            let batch = store.due_history_batch(&prod, 30_000 + i64::from(step), 10, true)?;
            assert_eq!(batch.len(), 1);
            store.record_history_failure(&batch, 30_000 + i64::from(step))?;
        }
        assert_eq!(store.pending_history_count(Some(&prod))?, 0);

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn clear_cache_keeps_profiles_and_pending_history() -> Result<(), CoreError> {
        let dir = temp_root("store-clear");
        let store = LocalStore::open_in_memory(&dir)?;
        let prod = ProfileId::new("prod")?;
        store.put_metadata(&prod, "track", "1", &"payload", 100)?;
        assert_eq!(store.cache_used_bytes()?, 0);
        let cover = store.put_cover(&prod, Id::from(1), Some(256), "image/jpeg", &[1; 6], 100)?;
        assert_eq!(store.cache_used_bytes()?, 6);

        store.clear_cache()?;
        assert_eq!(store.cache_used_bytes()?, 0);
        assert!(!cover.exists());
        assert_eq!(store.get_metadata::<String>(&prod, "track", "1")?, None);
        store.clear_cache()?;

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn trim_metadata_keeps_the_newest_entries() -> Result<(), CoreError> {
        let dir = temp_root("store-trim");
        let store = LocalStore::open_in_memory(&dir)?;
        let prod = ProfileId::new("prod")?;
        for id in 1..=5 {
            store.put_metadata(&prod, "track", &id.to_string(), &id, i64::from(id))?;
        }
        store.trim_metadata(2)?;
        for (id, kept) in [(1, false), (3, false), (4, true), (5, true)] {
            assert_eq!(
                store
                    .get_metadata::<i32>(&prod, "track", &id.to_string())?
                    .is_some(),
                kept,
                "track {id}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn a_smaller_budget_evicts_old_covers_without_a_new_insert() -> Result<(), CoreError> {
        let dir = temp_root("store-budget");
        let mut store = LocalStore::open_in_memory(&dir)?;
        let prod = ProfileId::new("prod")?;
        let old = store.put_cover(&prod, Id::from(1), Some(256), "image/jpeg", &[1; 6], 100)?;
        let new = store.put_cover(&prod, Id::from(2), Some(256), "image/jpeg", &[2; 6], 200)?;

        store.set_max_cover_cache_bytes(8);
        store.enforce_cover_budget()?;
        assert!(!old.exists());
        assert!(new.is_file());
        assert_eq!(store.get_cover(&prod, Id::from(1), Some(256), 300)?, None);

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cover_cache_evicts_least_recently_used_and_enforces_size_limit() -> Result<(), CoreError> {
        let dir = temp_root("store-test");
        let mut store = LocalStore::open_in_memory(&dir)?;
        store.set_max_cover_cache_bytes(10);
        let prod = ProfileId::new("prod")?;

        let first = store.put_cover(&prod, Id::from(1), Some(256), "image/jpeg", &[1; 6], 100)?;
        assert!(first.is_file());
        let second = store.put_cover(&prod, Id::from(2), Some(256), "image/png", &[2; 6], 200)?;
        assert!(second.is_file());
        assert!(
            !first.exists(),
            "oldest cover should be evicted under budget"
        );
        assert_eq!(store.get_cover(&prod, Id::from(1), Some(256), 300)?, None);
        assert_eq!(
            store.get_cover(&prod, Id::from(2), Some(256), 300)?,
            Some(second)
        );

        let oversized = vec![0u8; MAX_COVER_BYTES + 1];
        assert!(matches!(
            store.put_cover(&prod, Id::from(3), None, "image/jpeg", &oversized, 400),
            Err(CoreError::Storage(_))
        ));

        let jpg_path =
            store.put_cover(&prod, Id::from(4), Some(256), "image/jpeg", &[3; 4], 500)?;
        assert!(jpg_path.is_file());
        let png_path = store.put_cover(&prod, Id::from(4), Some(256), "image/png", &[4; 4], 600)?;
        assert!(png_path.is_file());
        assert!(!jpg_path.exists(), "replaced format file should be removed");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
