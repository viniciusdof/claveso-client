use std::fs;
use std::path::PathBuf;

use claveso_sdk::protocol::Id;
use rusqlite::{OptionalExtension, params};

use super::{LocalStore, remove_evicted, storage_err};
use crate::CoreError;
use crate::config::ProfileId;

/// Maximum size of a single cached cover image in bytes (10 MiB).
pub(crate) const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;

/// Which kind of entity owns a cached image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoverOwner {
    /// Album cover.
    Album,
    /// Artist image.
    Artist,
}

impl CoverOwner {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Artist => "artist",
        }
    }
}

/// Image bytes and validator to write into the cover cache.
pub(crate) struct CoverImage<'a> {
    pub(crate) content_type: &'a str,
    pub(crate) bytes: &'a [u8],
    pub(crate) etag: Option<&'a str>,
}

/// A cover file on disk with the data needed to revalidate it.
pub(crate) struct CachedCover {
    pub(crate) path: PathBuf,
    pub(crate) etag: Option<String>,
    pub(crate) last_accessed: i64,
}

impl LocalStore {
    /// Looks up a cached album cover on disk and refreshes its LRU timestamp.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database failure.
    pub fn get_cover(
        &self,
        profile_id: &ProfileId,
        owner: CoverOwner,
        item_id: Id,
        size: Option<u32>,
    ) -> Result<Option<CachedCover>, CoreError> {
        let size_key = i64::from(size.unwrap_or(0));
        let conn = self.lock()?;
        let row: Option<(String, Option<String>, i64)> = conn
            .query_row(
                "SELECT file_name, etag, last_accessed FROM cover_cache
                 WHERE profile_id = ?1 AND owner = ?2 AND item_id = ?3 AND size = ?4",
                params![profile_id.as_str(), owner.as_str(), item_id.get(), size_key],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(storage_err)?;
        let Some((file_name, etag, last_accessed)) = row else {
            return Ok(None);
        };
        let path = self.profile_cover_dir(profile_id).join(&file_name);
        if !path.is_file() {
            let _ = conn.execute(
                "DELETE FROM cover_cache
                 WHERE profile_id = ?1 AND owner = ?2 AND item_id = ?3 AND size = ?4",
                params![profile_id.as_str(), owner.as_str(), item_id.get(), size_key],
            );
            return Ok(None);
        }
        Ok(Some(CachedCover {
            path,
            etag,
            last_accessed,
        }))
    }

    /// Marks a cached cover as just used so it is not evicted or revalidated early.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database failure.
    pub fn touch_cover(
        &self,
        profile_id: &ProfileId,
        owner: CoverOwner,
        item_id: Id,
        size: Option<u32>,
        now_ms: i64,
    ) -> Result<(), CoreError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE cover_cache SET last_accessed = ?5
             WHERE profile_id = ?1 AND owner = ?2 AND item_id = ?3 AND size = ?4",
            params![
                profile_id.as_str(),
                owner.as_str(),
                item_id.get(),
                i64::from(size.unwrap_or(0)),
                now_ms
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    /// Writes an album cover atomically to disk and evicts least-recently-used covers if over budget.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] if `bytes` exceeds the cover size limit or I/O fails.
    pub fn put_cover(
        &self,
        profile_id: &ProfileId,
        owner: CoverOwner,
        item_id: Id,
        size: Option<u32>,
        image: &CoverImage<'_>,
        now_ms: i64,
    ) -> Result<PathBuf, CoreError> {
        let content_type = image.content_type;
        let bytes = image.bytes;
        let etag = image.etag;
        if bytes.len() > MAX_COVER_BYTES {
            return Err(CoreError::Storage(
                "cover payload exceeds size limit".to_owned(),
            ));
        }
        let dir = self.profile_cover_dir(profile_id);
        fs::create_dir_all(&dir).map_err(storage_err)?;
        let size_key = size.unwrap_or(0);
        let ext = cover_extension(content_type)?;
        let file_name = format!("{}_{}_{size_key}.{ext}", owner.as_str(), item_id.get());
        let final_path = dir.join(&file_name);
        crate::file::write_atomic(&final_path, bytes)?;

        let byte_len = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        let previous_file: Option<String> = tx
            .query_row(
                "SELECT file_name FROM cover_cache
                 WHERE profile_id = ?1 AND owner = ?2 AND item_id = ?3 AND size = ?4",
                params![
                    profile_id.as_str(),
                    owner.as_str(),
                    item_id.get(),
                    i64::from(size_key)
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;
        tx.execute(
            "INSERT INTO cover_cache (profile_id, owner, item_id, size, file_name, byte_len, last_accessed, etag)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(profile_id, owner, item_id, size) DO UPDATE SET
                file_name = excluded.file_name,
                byte_len = excluded.byte_len,
                last_accessed = excluded.last_accessed,
                etag = excluded.etag",
            params![
                profile_id.as_str(),
                owner.as_str(),
                item_id.get(),
                i64::from(size_key),
                file_name,
                byte_len,
                now_ms,
                etag,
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
            Some((profile_id, owner, item_id, size_key)),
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
        keep: Option<(&ProfileId, CoverOwner, Id, u32)>,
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
                "SELECT profile_id, owner, item_id, size, file_name, byte_len
                 FROM cover_cache
                 ORDER BY last_accessed ASC",
            )
            .map_err(storage_err)?;
        let candidates: Vec<(String, String, i64, i64, String, u64)> = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    u64::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
                ))
            })
            .map_err(storage_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_err)?;
        drop(stmt);

        for (evict_profile, evict_owner, evict_item, evict_size, evict_file, len) in candidates {
            if total <= self.max_cover_cache_bytes {
                break;
            }
            if keep.is_some_and(|(profile, owner, item, size)| {
                evict_profile == profile.as_str()
                    && evict_owner == owner.as_str()
                    && evict_item == item.get()
                    && evict_size == i64::from(size)
            }) {
                continue;
            }
            tx.execute(
                "DELETE FROM cover_cache
                 WHERE profile_id = ?1 AND owner = ?2 AND item_id = ?3 AND size = ?4",
                params![evict_profile, evict_owner, evict_item, evict_size],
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

fn cover_extension(content_type: &str) -> Result<&'static str, CoreError> {
    let mime = content_type.split(';').next().unwrap_or_default().trim();
    if mime.eq_ignore_ascii_case("image/jpeg") {
        Ok("jpg")
    } else if mime.eq_ignore_ascii_case("image/png") {
        Ok("png")
    } else if mime.eq_ignore_ascii_case("image/webp") {
        Ok("webp")
    } else {
        Err(CoreError::Storage(format!(
            "unsupported cover content type \"{content_type}\""
        )))
    }
}
