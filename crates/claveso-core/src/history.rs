//! Pure listening-history tracker, listen-rule evaluation, and retry backoff.

use claveso_sdk::protocol::{HistoryKind, Id, ListenRule, NewHistoryEntry};
use uuid::Uuid;

/// Default server listen rule: track >= 30 s and listened >= min(50%, 4 min).
pub const DEFAULT_LISTEN_RULE: ListenRule = ListenRule {
    min_track_ms: 30_000,
    percent: 50,
    max_ms: 240_000,
};

const BASE_BACKOFF_MS: u64 = 5_000;
const MAX_BACKOFF_MS: u64 = 30 * 60 * 1_000;

/// Evaluates whether a recorded play counts as a listen under `rule`.
#[must_use]
pub fn is_listen(entry: &NewHistoryEntry, track_duration_ms: u64, rule: ListenRule) -> bool {
    if entry.kind != HistoryKind::Play {
        return false;
    }
    if track_duration_ms < u64::from(rule.min_track_ms) {
        return false;
    }
    let share_ms = track_duration_ms
        .saturating_mul(u64::from(rule.percent))
        .div_ceil(100);
    let required_ms = if rule.max_ms > 0 {
        share_ms.min(u64::from(rule.max_ms))
    } else {
        share_ms
    };
    entry.listened_ms >= required_ms
}

/// Computes jittered exponential backoff in milliseconds for history outbox retries.
#[must_use]
pub fn retry_backoff_ms(attempts: u32, jitter_seed: u64) -> i64 {
    let shift = attempts.min(10);
    let base = BASE_BACKOFF_MS
        .saturating_mul(1_u64 << shift)
        .min(MAX_BACKOFF_MS);
    let jitter_window = (base / 4).max(1);
    let jitter = jitter_seed % jitter_window;
    i64::try_from(base.saturating_add(jitter)).unwrap_or(i64::MAX)
}

#[derive(Debug, Clone)]
struct ActiveListen {
    track_id: Id,
    started_at_ms: i64,
    accumulated_ms: u64,
    playing_since_ms: Option<i64>,
}

/// Pure state machine accumulating actual listened time for the active track.
#[derive(Debug, Default)]
pub struct ListenTracker {
    active: Option<ActiveListen>,
}

impl ListenTracker {
    /// Starts tracking a newly loaded track, emitting a `Skip` entry for any prior track.
    pub fn start_track(
        &mut self,
        track_id: Id,
        now_ms: i64,
        playing: bool,
    ) -> Option<NewHistoryEntry> {
        let prior = self.finish(HistoryKind::Skip, now_ms);
        self.active = Some(ActiveListen {
            track_id,
            started_at_ms: now_ms,
            accumulated_ms: 0,
            playing_since_ms: playing.then_some(now_ms),
        });
        prior
    }

    /// Marks the active track as playing at `now_ms`.
    pub fn mark_playing(&mut self, now_ms: i64) {
        if let Some(active) = &mut self.active
            && active.playing_since_ms.is_none()
        {
            active.playing_since_ms = Some(now_ms);
        }
    }

    /// Marks the active track as paused or buffering at `now_ms`.
    pub fn mark_paused(&mut self, now_ms: i64) {
        if let Some(active) = &mut self.active
            && let Some(since) = active.playing_since_ms.take()
        {
            let elapsed = u64::try_from(now_ms.saturating_sub(since)).unwrap_or(0);
            active.accumulated_ms = active.accumulated_ms.saturating_add(elapsed);
        }
    }

    /// Finishes the current track as a completed play or skip, returning an entry if heard.
    pub fn finish(&mut self, kind: HistoryKind, now_ms: i64) -> Option<NewHistoryEntry> {
        self.mark_paused(now_ms);
        let active = self.active.take()?;
        if active.accumulated_ms == 0 {
            return None;
        }
        Some(NewHistoryEntry {
            client_id: Uuid::new_v4().to_string(),
            track_id: active.track_id,
            kind,
            started_at: active.started_at_ms,
            listened_ms: active.accumulated_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen_rule_matches_server_thresholds() {
        let play = NewHistoryEntry {
            client_id: "id-1".to_owned(),
            track_id: Id::from(1),
            kind: HistoryKind::Play,
            started_at: 1_000,
            listened_ms: 100_000,
        };
        assert!(is_listen(&play, 200_000, DEFAULT_LISTEN_RULE));
        assert!(!is_listen(&play, 201_000, DEFAULT_LISTEN_RULE));
        assert!(!is_listen(&play, 29_000, DEFAULT_LISTEN_RULE));

        let long_play = NewHistoryEntry {
            listened_ms: 240_000,
            ..play.clone()
        };
        assert!(is_listen(&long_play, 900_000, DEFAULT_LISTEN_RULE));

        let skip = NewHistoryEntry {
            kind: HistoryKind::Skip,
            ..play
        };
        assert!(!is_listen(&skip, 200_000, DEFAULT_LISTEN_RULE));
    }

    #[test]
    fn tracker_accumulates_only_playing_intervals() {
        let mut tracker = ListenTracker::default();
        assert!(tracker.start_track(Id::from(7), 1_000, true).is_none());
        tracker.mark_paused(11_000);
        tracker.mark_playing(50_000);
        let entry = tracker.finish(HistoryKind::Play, 65_000);
        let Some(entry) = entry else {
            panic!("expected history entry");
        };
        assert_eq!(entry.track_id, Id::from(7));
        assert_eq!(entry.kind, HistoryKind::Play);
        assert_eq!(entry.started_at, 1_000);
        assert_eq!(entry.listened_ms, 25_000);
        assert_ne!(entry.client_id, "");
    }

    #[test]
    fn retry_backoff_grows_and_caps() {
        let first = retry_backoff_ms(0, 0);
        let second = retry_backoff_ms(1, 0);
        let capped = retry_backoff_ms(20, 0);
        assert!(second > first);
        assert_eq!(capped, 30 * 60 * 1_000);
    }
}
