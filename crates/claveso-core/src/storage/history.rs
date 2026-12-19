use claveso_sdk::protocol::{HistoryKind, Id, NewHistoryEntry};
use rusqlite::params;
use tracing::warn;

use super::{LocalStore, storage_err};
use crate::CoreError;
use crate::config::ProfileId;
use crate::history::retry_backoff_ms;

/// Queued listening history row awaiting delivery to `claveso-server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingHistoryRow {
    /// Idempotent history payload to send.
    pub(crate) entry: NewHistoryEntry,
    /// Number of failed delivery attempts so far.
    pub(crate) attempts: u32,
}

impl LocalStore {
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
        let mut corrupt = Vec::new();
        for row in rows {
            let (client_id, track_id, kind, started_at, listened_ms, attempts) =
                row.map_err(storage_err)?;
            match parse_history_kind(&kind) {
                Ok(kind) => out.push(PendingHistoryRow {
                    entry: NewHistoryEntry {
                        client_id,
                        track_id: Id::from(track_id),
                        kind,
                        started_at,
                        listened_ms: u64::try_from(listened_ms).unwrap_or(0),
                    },
                    attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
                }),
                Err(err) => {
                    warn!(%err, %client_id, %kind, "removing history entry with unknown kind");
                    corrupt.push(client_id);
                }
            }
        }
        drop(stmt);
        for client_id in corrupt {
            conn.execute(
                "DELETE FROM pending_history WHERE client_id = ?1",
                params![client_id],
            )
            .map_err(storage_err)?;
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
}

const fn history_kind_str(kind: HistoryKind) -> &'static str {
    match kind {
        HistoryKind::Play => "play",
        HistoryKind::Skip => "skip",
    }
}

fn parse_history_kind(raw: &str) -> Result<HistoryKind, CoreError> {
    match raw {
        "play" => Ok(HistoryKind::Play),
        "skip" => Ok(HistoryKind::Skip),
        _ => Err(CoreError::Storage(format!(
            "unknown history kind \"{raw}\""
        ))),
    }
}
