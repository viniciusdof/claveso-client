use std::fs;
use std::path::PathBuf;

use claveso_sdk::protocol::Id;
use rusqlite::{OptionalExtension, params};

use super::{LocalStore, remove_evicted, storage_err};
use crate::CoreError;
use crate::config::ProfileId;

/// Maximum size of a single cached cover image in bytes (10 MiB).
pub(crate) const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;

impl LocalStore {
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
    /// Returns [`CoreError::Storage`] if `bytes` exceeds the cover size limit or I/O fails.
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
