use std::sync::Arc;

use claveso_sdk::protocol::{HistoryReceipt, NewHistoryEntry, limits::MAX_HISTORY_BATCH};
use tracing::warn;

use super::{CoreActor, Reply};
use crate::CoreError;
use crate::clock::now_unix_ms;
use crate::config::ProfileId;
use crate::storage::PendingHistoryRow;

impl CoreActor {
    pub(super) fn flush_history(&mut self, force: bool) {
        if self.history_flushing {
            self.history_force_pending |= force;
            return;
        }
        let (Some(profile), Some(gateway)) = (&self.active_profile, &self.active_gateway) else {
            return;
        };
        let profile_id = profile.id.clone();
        let gateway = Arc::clone(gateway);
        let now = now_unix_ms();
        let batch =
            match self
                .store
                .due_history_batch(&profile_id, now, MAX_HISTORY_BATCH.min(100), force)
            {
                Ok(rows) if !rows.is_empty() => rows,
                _ => return,
            };

        self.history_flushing = true;
        let entries: Vec<_> = batch.iter().map(|row| row.entry.clone()).collect();
        self.spawn_reply(async move {
            let result = gateway.record_history(&entries).await;
            Reply::Apply(Box::new(move |actor: &mut Self| {
                actor.finish_history_flush(&profile_id, batch, result, now);
            }))
        });
    }

    fn finish_history_flush(
        &mut self,
        profile_id: &ProfileId,
        batch: Vec<PendingHistoryRow>,
        result: Result<HistoryReceipt, CoreError>,
        now: i64,
    ) {
        self.history_flushing = false;
        match result {
            Ok(_) => {
                let ids: Vec<String> = batch.into_iter().map(|r| r.entry.client_id).collect();
                let _ = self.store.delete_history(&ids);
            }
            Err(CoreError::Validation(reason)) => {
                warn!(%reason, batch_size = batch.len(), "dropping permanently rejected history batch");
                let ids: Vec<String> = batch.into_iter().map(|r| r.entry.client_id).collect();
                let _ = self.store.delete_history(&ids);
            }
            Err(err) => {
                warn!(%err, batch_size = batch.len(), "failed to flush listening history");
                let _ = self.store.record_history_failure(&batch, now);
            }
        }
        self.refresh_pending_history_count(profile_id);
        if std::mem::take(&mut self.history_force_pending) {
            self.flush_history(true);
        }
    }

    pub(super) fn refresh_pending_history_count(&self, profile_id: &ProfileId) {
        let count = self
            .store
            .pending_history_count(Some(profile_id))
            .unwrap_or(0);
        self.shared.update_snapshot(|snapshot| {
            snapshot.pending_history_count = count;
        });
    }

    pub(super) fn record_completed_history(&mut self, entry: &NewHistoryEntry) {
        let Some(profile_id) = self.active_profile.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        if let Err(err) = self.store.enqueue_history(&profile_id, entry) {
            warn!(%err, "failed to persist history entry");
            return;
        }
        self.refresh_pending_history_count(&profile_id);
        self.flush_history(false);
    }
}
