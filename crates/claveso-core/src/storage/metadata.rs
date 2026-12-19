use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use super::{LocalStore, storage_err};
use crate::CoreError;
use crate::config::ProfileId;

/// Maximum serialized metadata payload stored in SQLite (2 MiB).
pub(crate) const MAX_METADATA_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

impl LocalStore {
    /// Keeps only the `max_rows` most recently written metadata entries.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database failure.
    pub fn trim_metadata(&self, max_rows: u32) -> Result<(), CoreError> {
        let conn = self.metadata_lock()?;
        conn.execute(
            "DELETE FROM metadata_cache WHERE rowid IN (
                SELECT rowid FROM metadata_cache ORDER BY updated_at DESC LIMIT -1 OFFSET ?1
            )",
            params![max_rows],
        )
        .map_err(storage_err)?;
        Ok(())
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
        let conn = self.metadata_lock()?;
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
        let conn = self.metadata_lock()?;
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
        match serde_json::from_str(&payload) {
            Ok(value) => Ok(Some(value)),
            Err(err) => {
                warn!(%err, %profile_id, %kind, %item_id, "removing corrupt metadata cache entry");
                conn.execute(
                    "DELETE FROM metadata_cache
                     WHERE profile_id = ?1 AND kind = ?2 AND item_id = ?3",
                    params![profile_id.as_str(), kind, item_id],
                )
                .map_err(storage_err)?;
                Ok(None)
            }
        }
    }

    /// Loads several cached JSON metadata entries, deleting any corrupt rows.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on database query or cleanup failure.
    pub fn get_metadata_many<T: DeserializeOwned>(
        &self,
        profile_id: &ProfileId,
        kind: &str,
        item_ids: &[String],
    ) -> Result<HashMap<String, T>, CoreError> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = serde_json::to_string(item_ids).map_err(storage_err)?;
        let conn = self.metadata_lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT item_id, payload FROM metadata_cache
                 WHERE profile_id = ?1 AND kind = ?2
                   AND item_id IN (SELECT value FROM json_each(?3))",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![profile_id.as_str(), kind, ids], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(storage_err)?;
        let mut out = HashMap::new();
        let mut corrupt = Vec::new();
        for row in rows {
            let (id, payload) = row.map_err(storage_err)?;
            match serde_json::from_str(&payload) {
                Ok(value) => {
                    out.insert(id, value);
                }
                Err(err) => {
                    warn!(%err, %profile_id, %kind, %id, "removing corrupt metadata cache entry");
                    corrupt.push(id);
                }
            }
        }
        drop(stmt);
        for id in corrupt {
            conn.execute(
                "DELETE FROM metadata_cache
                 WHERE profile_id = ?1 AND kind = ?2 AND item_id = ?3",
                params![profile_id.as_str(), kind, id],
            )
            .map_err(storage_err)?;
        }
        Ok(out)
    }
}
