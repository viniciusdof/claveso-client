//! Pure playback orchestration, `ReplayGain` 2.0, and Connect reconciliation.

use claveso_sdk::ConnectState;
use claveso_sdk::protocol::{
    Id, Playback, Repeat, ReplayGain, ServerInfo, SessionCommand, SessionState,
};

use crate::config::{AudioQuality, ReplayGainMode};

/// Drift threshold in milliseconds before sending a periodic `PlayerReport`.
pub const REPORT_DRIFT_THRESHOLD_MS: u64 = 3_000;

/// Seek tolerance in milliseconds before forcing a local seek during Connect reconciliation.
pub const SEEK_RECONCILE_THRESHOLD_MS: u64 = 2_000;

const MAX_LINEAR_GAIN: f64 = 16.0;

/// Active local playback state tracked by the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivePlayback {
    /// Current zero-based queue index.
    pub queue_index: usize,
    /// Currently loaded track identifier.
    pub track_id: Id,
    /// Whether local output is currently paused.
    pub paused: bool,
    /// Last known playback position in milliseconds.
    pub position_ms: u64,
    /// Last applied volume percentage (`0..=100`).
    pub volume: u8,
}

/// Desired action on the local [`crate::AudioBackend`] derived from Connect state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackAction {
    /// Local output already matches session state.
    None,
    /// Stop local output and release active playback.
    Stop,
    /// Load and start (or pause) a track from the Connect queue.
    Load {
        /// Zero-based queue index.
        queue_index: usize,
        /// Track identifier.
        track_id: Id,
        /// Starting position in milliseconds.
        position_ms: u64,
        /// Whether playback should remain paused after loading.
        paused: bool,
    },
    /// Pause the currently loaded track.
    Pause,
    /// Resume the currently paused track.
    Resume,
    /// Seek within the currently loaded track.
    Seek {
        /// Target position in milliseconds.
        position_ms: u64,
    },
}

/// Selected streaming strategy for opening a track from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamPlan {
    /// Stream the original file directly (supports HTTP `Range`).
    Original {
        /// Initial byte offset.
        offset_bytes: u64,
    },
    /// Stream a live server transcode starting at `start_ms`.
    Transcode {
        /// Validated profile identifier advertised by the server.
        profile: String,
        /// Starting timestamp offset in milliseconds.
        start_ms: u64,
    },
}

/// Computes a peak-protected linear `ReplayGain` 2.0 multiplier.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "clamped finite f64 gain fits cleanly in f32"
)]
pub fn compute_replay_gain_linear(
    mode: ReplayGainMode,
    preamp_db: f64,
    rg: Option<ReplayGain>,
) -> f32 {
    if mode == ReplayGainMode::Off {
        return 1.0;
    }
    let Some(rg) = rg else {
        return 1.0;
    };
    let (gain_db, peak) = match mode {
        ReplayGainMode::Off => return 1.0,
        ReplayGainMode::Track => (rg.track_gain_db, rg.track_peak),
        ReplayGainMode::Album => (
            rg.album_gain_db.unwrap_or(rg.track_gain_db),
            rg.album_peak.unwrap_or(rg.track_peak),
        ),
    };
    let effective_db = if preamp_db.is_finite() {
        gain_db + preamp_db
    } else {
        gain_db
    };
    if !effective_db.is_finite() {
        return 1.0;
    }
    let mut linear = 10_f64.powf(effective_db / 20.0);
    if peak.is_finite() && peak > 0.0 {
        linear = linear.min(1.0 / peak);
    }
    linear.clamp(0.0, MAX_LINEAR_GAIN) as f32
}

/// Resolves the streaming plan against server-advertised transcode profiles.
#[must_use]
pub fn resolve_stream_plan(
    quality: &AudioQuality,
    server_info: &ServerInfo,
    start_ms: u64,
) -> StreamPlan {
    if let AudioQuality::Transcode { profile } = quality
        && server_info.features.transcoding
        && server_info
            .transcode_profiles
            .iter()
            .any(|candidate| candidate.id == *profile)
    {
        return StreamPlan::Transcode {
            profile: profile.clone(),
            start_ms,
        };
    }
    StreamPlan::Original { offset_bytes: 0 }
}

/// Returns whether `quality` can be streamed from the advertised server capabilities.
#[must_use]
pub(crate) fn quality_offered(quality: &AudioQuality, server_info: Option<&ServerInfo>) -> bool {
    let AudioQuality::Transcode { profile } = quality else {
        return true;
    };
    server_info.is_none_or(|info| {
        info.features.transcoding
            && info
                .transcode_profiles
                .iter()
                .any(|candidate| candidate.id == *profile)
    })
}

/// Reconciles local playback state with the authoritative Connect `session`.
#[must_use]
pub fn reconcile_connect(
    current: Option<&ActivePlayback>,
    connect: &ConnectState,
    player_mode: bool,
    server_now_ms: i64,
) -> PlaybackAction {
    if !player_mode || connect.session.active_device != Some(connect.device_id) {
        return if current.is_some() {
            PlaybackAction::Stop
        } else {
            PlaybackAction::None
        };
    }

    let (queue_index, target_paused, target_pos_ms) = match connect.session.playback {
        Playback::Stopped => {
            return if current.is_some() {
                PlaybackAction::Stop
            } else {
                PlaybackAction::None
            };
        }
        Playback::Paused { index, position_ms } => (index, true, position_ms),
        Playback::Buffering { index, position_ms } => (index, false, position_ms),
        Playback::Playing { index, .. } => (
            index,
            false,
            connect
                .session
                .playback
                .position_at(server_now_ms)
                .unwrap_or(0),
        ),
    };

    let Some(&track_id) = connect.session.queue.get(queue_index) else {
        return if current.is_some() {
            PlaybackAction::Stop
        } else {
            PlaybackAction::None
        };
    };

    let Some(active) = current else {
        return PlaybackAction::Load {
            queue_index,
            track_id,
            position_ms: target_pos_ms,
            paused: target_paused,
        };
    };

    if active.queue_index != queue_index || active.track_id != track_id {
        return PlaybackAction::Load {
            queue_index,
            track_id,
            position_ms: target_pos_ms,
            paused: target_paused,
        };
    }

    if active.position_ms.abs_diff(target_pos_ms) >= SEEK_RECONCILE_THRESHOLD_MS {
        return PlaybackAction::Seek {
            position_ms: target_pos_ms,
        };
    }

    if target_paused && !active.paused {
        return PlaybackAction::Pause;
    }
    if !target_paused && active.paused {
        return PlaybackAction::Resume;
    }

    PlaybackAction::None
}

/// Computes the next `(queue_index, track_id)` to prefetch for gapless playback.
#[must_use]
pub fn next_prefetch_track(session: &SessionState) -> Option<(usize, Id)> {
    let current_index = session.playback.index()?;
    if session.queue.is_empty() {
        return None;
    }
    if session.repeat == Repeat::One {
        return session
            .queue
            .get(current_index)
            .copied()
            .map(|id| (current_index, id));
    }

    let next_index = if let Some(order) = &session.shuffle {
        let pos = order.iter().position(|&idx| idx == current_index)?;
        if let Some(&idx) = order.get(pos + 1) {
            idx
        } else if session.repeat == Repeat::All {
            *order.first()?
        } else {
            return None;
        }
    } else if current_index + 1 < session.queue.len() {
        current_index + 1
    } else if session.repeat == Repeat::All {
        0
    } else {
        return None;
    };

    session
        .queue
        .get(next_index)
        .copied()
        .map(|id| (next_index, id))
}

/// Returns whether position drift warrants a `SessionCommand::PlayerReport`.
#[must_use]
pub const fn should_report_drift(reported_ms: u64, actual_ms: u64, threshold_ms: u64) -> bool {
    reported_ms.abs_diff(actual_ms) >= threshold_ms
}

pub(crate) const fn toggle_command(playback: Playback) -> SessionCommand {
    match playback {
        Playback::Playing { .. } | Playback::Buffering { .. } => SessionCommand::Pause,
        Playback::Paused { .. } | Playback::Stopped => SessionCommand::Resume,
    }
}

#[cfg(test)]
mod tests {
    use claveso_sdk::ConnectStatus;
    use claveso_sdk::protocol::{Invitations, ServerFeatures, TranscodeProfile};

    use super::*;

    fn sample_server_info(transcoding: bool) -> ServerInfo {
        ServerInfo {
            name: "claveso".to_owned(),
            version: "0.1.0".to_owned(),
            api_version: "v1".to_owned(),
            connect_protocol_version: 1,
            transcode_profiles: vec![TranscodeProfile {
                id: "opus-128".to_owned(),
                codec: "opus".to_owned(),
                container: "ogg".to_owned(),
                bitrate_kbps: 128,
            }],
            cover_sizes: vec![256, 512],
            connectors: Vec::new(),
            features: ServerFeatures {
                connect: true,
                transcoding,
                openapi: true,
                analysis: true,
                shared_devices: true,
                jam: true,
            },
        }
    }

    fn sample_connect(active_device: Option<Id>, playback: Playback) -> ConnectState {
        ConnectState {
            status: ConnectStatus::Connected,
            device_id: Id::from(10),
            session: SessionState {
                id: Id::from(1),
                seq: 1,
                queue: vec![Id::from(100), Id::from(200), Id::from(300)],
                playback,
                active_device,
                volume: 80,
                shuffle: None,
                repeat: Repeat::Off,
                members: Vec::new(),
            },
            devices: Vec::new(),
            invitations: Invitations::default(),
            clock_offset_ms: 0,
        }
    }

    #[test]
    fn replay_gain_applies_peak_limiting_and_album_fallback() {
        let loud = ReplayGain {
            track_gain_db: 6.0,
            track_peak: 0.8,
            album_gain_db: None,
            album_peak: None,
        };
        let gain = compute_replay_gain_linear(ReplayGainMode::Track, 0.0, Some(loud));
        assert!(
            (gain - 1.25).abs() < 1e-4,
            "positive gain must not clip peak"
        );

        let album_fallback = compute_replay_gain_linear(ReplayGainMode::Album, 0.0, Some(loud));
        assert!((album_fallback - 1.25).abs() < 1e-4);

        assert!(
            (compute_replay_gain_linear(ReplayGainMode::Off, 6.0, Some(loud)) - 1.0).abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn stream_plan_validates_advertised_transcode_profiles() {
        let info = sample_server_info(true);
        assert_eq!(
            resolve_stream_plan(
                &AudioQuality::Transcode {
                    profile: "opus-128".to_owned()
                },
                &info,
                4_000,
            ),
            StreamPlan::Transcode {
                profile: "opus-128".to_owned(),
                start_ms: 4_000,
            }
        );
        assert_eq!(
            resolve_stream_plan(
                &AudioQuality::Transcode {
                    profile: "unknown".to_owned()
                },
                &info,
                4_000,
            ),
            StreamPlan::Original { offset_bytes: 0 }
        );
        assert_eq!(
            resolve_stream_plan(
                &AudioQuality::Transcode {
                    profile: "opus-128".to_owned()
                },
                &sample_server_info(false),
                4_000,
            ),
            StreamPlan::Original { offset_bytes: 0 }
        );
    }

    #[test]
    fn reconcile_stops_when_transferred_away_or_remote_only() {
        let active = ActivePlayback {
            queue_index: 0,
            track_id: Id::from(100),
            paused: false,
            position_ms: 5_000,
            volume: 80,
        };
        let other_device = sample_connect(
            Some(Id::from(99)),
            Playback::Playing {
                index: 0,
                position_ms: 5_000,
                anchored_at_ms: 1_000,
            },
        );
        assert_eq!(
            reconcile_connect(Some(&active), &other_device, true, 1_500),
            PlaybackAction::Stop
        );

        let self_device = sample_connect(
            Some(Id::from(10)),
            Playback::Playing {
                index: 0,
                position_ms: 5_000,
                anchored_at_ms: 1_000,
            },
        );
        assert_eq!(
            reconcile_connect(Some(&active), &self_device, false, 1_500),
            PlaybackAction::Stop
        );
    }

    #[test]
    fn reconcile_loads_seeks_and_toggles_pause() {
        let playing = sample_connect(
            Some(Id::from(10)),
            Playback::Playing {
                index: 1,
                position_ms: 2_000,
                anchored_at_ms: 1_000,
            },
        );
        assert_eq!(
            reconcile_connect(None, &playing, true, 1_500),
            PlaybackAction::Load {
                queue_index: 1,
                track_id: Id::from(200),
                position_ms: 2_500,
                paused: false,
            }
        );

        let active = ActivePlayback {
            queue_index: 1,
            track_id: Id::from(200),
            paused: false,
            position_ms: 2_500,
            volume: 80,
        };
        assert_eq!(
            reconcile_connect(Some(&active), &playing, true, 5_000),
            PlaybackAction::Seek { position_ms: 6_000 }
        );

        let paused = sample_connect(
            Some(Id::from(10)),
            Playback::Paused {
                index: 1,
                position_ms: 2_600,
            },
        );
        assert_eq!(
            reconcile_connect(Some(&active), &paused, true, 5_000),
            PlaybackAction::Pause
        );
    }

    #[test]
    fn next_prefetch_respects_shuffle_and_repeat() {
        let mut session = SessionState {
            queue: vec![Id::from(10), Id::from(20), Id::from(30)],
            playback: Playback::Paused {
                index: 2,
                position_ms: 0,
            },
            repeat: Repeat::Off,
            ..SessionState::default()
        };
        assert_eq!(next_prefetch_track(&session), None);

        session.repeat = Repeat::All;
        assert_eq!(next_prefetch_track(&session), Some((0, Id::from(10))));

        session.repeat = Repeat::One;
        assert_eq!(next_prefetch_track(&session), Some((2, Id::from(30))));

        session.repeat = Repeat::Off;
        session.shuffle = Some(vec![2, 0, 1]);
        assert_eq!(next_prefetch_track(&session), Some((0, Id::from(10))));
    }
}
