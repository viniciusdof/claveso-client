use std::sync::Arc;

use claveso_sdk::protocol::{HistoryReceipt, NewHistoryEntry, limits::MAX_HISTORY_BATCH};
use tracing::warn;

use super::{CoreActor, Reply};
use crate::CoreError;
use crate::config::ProfileId;
use crate::storage::PendingHistoryRow;

#[derive(Debug, Default)]
struct HistoryDelivery {
    settled: Vec<String>,
    unsent: Vec<PendingHistoryRow>,
}

async fn deliver_history<F, Fut>(batch: Vec<PendingHistoryRow>, mut send: F) -> HistoryDelivery
where
    F: FnMut(Vec<NewHistoryEntry>) -> Fut,
    Fut: Future<Output = Result<HistoryReceipt, CoreError>>,
{
    let mut delivery = HistoryDelivery::default();
    let mut queue = vec![batch];
    while let Some(mut rows) = queue.pop() {
        let entries = rows.iter().map(|row| row.entry.clone()).collect();
        match send(entries).await {
            Err(CoreError::Validation(_)) if rows.len() > 1 => {
                let second_half = rows.split_off(rows.len() / 2);
                queue.push(second_half);
                queue.push(rows);
                continue;
            }
            Err(CoreError::Validation(reason)) => {
                for NewHistoryEntry {
                    client_id,
                    track_id,
                    ..
                } in rows.iter().map(|r| &r.entry)
                {
                    warn!(%client_id, %track_id, %reason, "dropping permanently rejected history entry");
                }
            }
            Err(err) => {
                delivery.unsent = rows;
                delivery.unsent.extend(queue.into_iter().rev().flatten());
                warn!(%err, unsent = delivery.unsent.len(), "failed to flush listening history");
                break;
            }
            Ok(_) => {}
        }
        delivery
            .settled
            .extend(rows.into_iter().map(|row| row.entry.client_id));
    }
    delivery
}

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
        let now = self.clock.now_ms();
        let batch =
            match self
                .store
                .due_history_batch(&profile_id, now, MAX_HISTORY_BATCH.min(100), force)
            {
                Ok(rows) if !rows.is_empty() => rows,
                Ok(_) => return,
                Err(err) => {
                    warn!(%err, "failed to load pending listening history");
                    return;
                }
            };

        self.history_flushing = true;
        self.spawn_reply(async move {
            let delivery = deliver_history(batch, |entries| {
                let gateway = Arc::clone(&gateway);
                async move { gateway.record_history(&entries).await }
            })
            .await;
            Reply::Apply(Box::new(move |actor: &mut Self| {
                actor.finish_history_flush(&profile_id, &delivery, now);
            }))
        });
    }

    fn finish_history_flush(
        &mut self,
        profile_id: &ProfileId,
        delivery: &HistoryDelivery,
        now: i64,
    ) {
        self.history_flushing = false;
        let _ = self.store.delete_history(&delivery.settled);
        let _ = self.store.record_history_failure(&delivery.unsent, now);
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

#[cfg(test)]
mod tests {
    use claveso_sdk::protocol::{HistoryKind, Id};

    use super::*;

    fn rows(count: i64) -> Vec<PendingHistoryRow> {
        (0..count)
            .map(|n| PendingHistoryRow {
                entry: NewHistoryEntry {
                    client_id: n.to_string(),
                    track_id: Id::from(n),
                    kind: HistoryKind::Play,
                    started_at: n,
                    listened_ms: 1,
                },
                attempts: 0,
            })
            .collect()
    }

    fn deliver(
        count: i64,
        mut respond: impl FnMut(&[String]) -> Result<(), CoreError>,
    ) -> Result<HistoryDelivery, CoreError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(runtime.block_on(deliver_history(rows(count), |entries| {
            let ids: Vec<_> = entries.into_iter().map(|entry| entry.client_id).collect();
            let result = respond(&ids).map(|()| HistoryReceipt {
                recorded: 0,
                skipped: 0,
            });
            async move { result }
        })))
    }

    #[test]
    fn one_bad_entry_does_not_discard_the_rest_of_the_batch() -> Result<(), CoreError> {
        let mut accepted = Vec::new();
        let mut requests = 0;
        let delivery = deliver(100, |ids| {
            requests += 1;
            if ids.iter().any(|id| id == "37") {
                return Err(CoreError::Validation("bad entry".to_owned()));
            }
            accepted.extend_from_slice(ids);
            Ok(())
        })?;

        let expected: Vec<_> = (0..100)
            .filter(|n| *n != 37)
            .map(|n| n.to_string())
            .collect();
        assert_eq!(accepted, expected);
        assert_eq!(delivery.settled.len(), 100);
        assert_eq!(delivery.unsent, []);
        assert!(requests <= 15, "took {requests} requests");
        Ok(())
    }

    #[test]
    fn losing_the_connection_while_splitting_keeps_unsent_entries() -> Result<(), CoreError> {
        let delivery = deliver(8, |ids| {
            if ids.iter().any(|id| id == "0") {
                Err(CoreError::Validation("bad entry".to_owned()))
            } else if ids.iter().any(|id| id == "2") {
                Err(CoreError::Disconnected("offline".to_owned()))
            } else {
                Ok(())
            }
        })?;

        assert_eq!(delivery.settled, ["0", "1"]);
        let unsent: Vec<_> = delivery
            .unsent
            .iter()
            .map(|row| row.entry.client_id.as_str())
            .collect();
        assert_eq!(unsent, ["2", "3", "4", "5", "6", "7"]);
        Ok(())
    }
}
