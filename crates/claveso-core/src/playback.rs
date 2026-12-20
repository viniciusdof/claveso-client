//! Pure playback orchestration and Connect reconciliation.

use claveso_sdk::ConnectState;
use claveso_sdk::protocol::{Id, Playback, Repeat, ServerInfo, SessionCommand, SessionState};

use crate::config::AudioQuality;

/// Drift threshold in milliseconds before sending a periodic `PlayerReport`.
pub(crate) const REPORT_DRIFT_THRESHOLD_MS: u64 = 3_000;

/// Seek tolerance in milliseconds before forcing a local seek during Connect reconciliation.
pub(crate) const SEEK_RECONCILE_THRESHOLD_MS: u64 = 2_000;

/// Active local playback state tracked by the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivePlayback {
    /// Current zero-based queue index.
    pub(crate) queue_index: usize,
    /// Currently loaded track identifier.
    pub(crate) track_id: Id,
    /// Whether local output is currently paused.
    pub(crate) paused: bool,
    /// Last known playback position in milliseconds.
    pub(crate) position_ms: u64,
    /// Last applied volume percentage (`0..=100`).
    pub(crate) volume: u8,
}

/// Desired action on the local [`crate::AudioBackend`] derived from Connect state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlaybackAction {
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

/// Cap used when the server advertises no transcode profiles.
pub(crate) const AUTO_FALLBACK_MAX_BITRATE_KBPS: u32 = 256;

/// Containers the client can decode, offered to server-side negotiation.
pub(crate) const AUTO_ACCEPT: [&str; 7] = ["flac", "ogg", "adts", "m4a", "mp3", "wav", "aiff"];

/// Highest advertised profile bitrate, or the fallback cap when none is listed.
#[must_use]
pub(crate) fn auto_max_bitrate(server_info: &ServerInfo) -> u32 {
    server_info
        .transcode_profiles
        .iter()
        .map(|profile| profile.bitrate_kbps)
        .max()
        .unwrap_or(AUTO_FALLBACK_MAX_BITRATE_KBPS)
}

/// Selected streaming strategy for opening a track from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamPlan {
    /// Stream the original file directly (supports HTTP `Range`).
    Original,
    /// Stream a live server transcode starting at `start_ms`.
    Transcode {
        /// Validated profile identifier advertised by the server.
        profile: String,
        /// Starting timestamp offset in milliseconds.
        start_ms: u64,
    },
    /// Let the server choose direct playback or a compatible transcode.
    Negotiated {
        /// Maximum accepted bitrate in kbps.
        max_bitrate_kbps: u32,
        /// Accepted container identifiers.
        accept: Vec<String>,
        /// Starting timestamp offset in milliseconds.
        start_ms: u64,
    },
}

/// Resolves the streaming plan against server-advertised transcode profiles.
#[must_use]
pub(crate) fn resolve_stream_plan(
    quality: &AudioQuality,
    server_info: &ServerInfo,
    start_ms: u64,
) -> StreamPlan {
    match quality {
        AudioQuality::Transcode { profile }
            if server_info.features.transcoding
                && server_info
                    .transcode_profiles
                    .iter()
                    .any(|candidate| candidate.id == *profile) =>
        {
            StreamPlan::Transcode {
                profile: profile.clone(),
                start_ms,
            }
        }
        AudioQuality::Auto if server_info.features.transcoding => StreamPlan::Negotiated {
            max_bitrate_kbps: auto_max_bitrate(server_info),
            accept: AUTO_ACCEPT
                .iter()
                .map(|token| (*token).to_owned())
                .collect(),
            start_ms,
        },
        _ => StreamPlan::Original,
    }
}

/// Returns whether `quality` can be streamed from the advertised server capabilities.
#[must_use]
pub(crate) fn quality_offered(quality: &AudioQuality, server_info: Option<&ServerInfo>) -> bool {
    match quality {
        AudioQuality::Original => true,
        AudioQuality::Auto => server_info.is_none_or(|info| info.features.transcoding),
        AudioQuality::Transcode { profile } => server_info.is_none_or(|info| {
            info.features.transcoding
                && info
                    .transcode_profiles
                    .iter()
                    .any(|candidate| candidate.id == *profile)
        }),
    }
}

/// Reconciles local playback state with the authoritative Connect `session`.
#[must_use]
pub(crate) fn reconcile_connect(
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
pub(crate) fn next_prefetch_track(session: &SessionState) -> Option<(usize, Id)> {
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
pub(crate) const fn should_report_drift(
    reported_ms: u64,
    actual_ms: u64,
    threshold_ms: u64,
) -> bool {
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
            StreamPlan::Original
        );
        assert_eq!(
            resolve_stream_plan(
                &AudioQuality::Transcode {
                    profile: "opus-128".to_owned()
                },
                &sample_server_info(false),
                4_000,
            ),
            StreamPlan::Original
        );
    }

    #[test]
    fn auto_stream_plan_negotiates_with_cap_and_decode_accept_list() {
        let info = sample_server_info(true);
        assert_eq!(
            resolve_stream_plan(&AudioQuality::Auto, &info, 4_000),
            StreamPlan::Negotiated {
                max_bitrate_kbps: 128,
                accept: AUTO_ACCEPT
                    .iter()
                    .map(|token| (*token).to_owned())
                    .collect(),
                start_ms: 4_000,
            }
        );
        let mut faster = info.clone();
        faster
            .transcode_profiles
            .push(claveso_sdk::protocol::TranscodeProfile {
                id: "opus-512".to_owned(),
                codec: "opus".to_owned(),
                container: "ogg".to_owned(),
                bitrate_kbps: 512,
            });
        assert_eq!(
            resolve_stream_plan(&AudioQuality::Auto, &faster, 0),
            StreamPlan::Negotiated {
                max_bitrate_kbps: 512,
                accept: AUTO_ACCEPT
                    .iter()
                    .map(|token| (*token).to_owned())
                    .collect(),
                start_ms: 0,
            }
        );
        assert_eq!(
            resolve_stream_plan(&AudioQuality::Auto, &sample_server_info(false), 0),
            StreamPlan::Original
        );
        assert!(quality_offered(&AudioQuality::Auto, Some(&info)));
        assert!(!quality_offered(
            &AudioQuality::Auto,
            Some(&sample_server_info(false))
        ));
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
