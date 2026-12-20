use std::sync::Arc;

use claveso_sdk::ConnectState;
use claveso_sdk::protocol::{HistoryKind, Id, Playback, SessionCommand, SessionState};

use super::{CoreActor, StreamKind};
use crate::config::{AudioQuality, MAX_PREAMP_DB, MIN_PREAMP_DB};
use crate::history::counts_as_listen;
use crate::playback::{
    ActivePlayback, PlaybackAction, REPORT_DRIFT_THRESHOLD_MS, StreamPlan, next_prefetch_track,
    resolve_stream_plan, should_report_drift, toggle_command,
};
use crate::ports::{
    AudioEvent, AudioSource, MediaCommand, MediaMetadata, MediaPlaybackState, ServerGateway,
};
use crate::replay_gain::compute_replay_gain_linear;
use crate::snapshot::LocalPosition;
use crate::{AppSnapshot, CoreError, ReplayGainMode, RequestId};

impl CoreActor {
    pub(super) fn handle_set_replay_gain(
        &mut self,
        request_id: RequestId,
        mode: ReplayGainMode,
        preamp_db: f64,
    ) {
        if !preamp_db.is_finite() || !(MIN_PREAMP_DB..=MAX_PREAMP_DB).contains(&preamp_db) {
            self.emit_error(
                Some(request_id),
                CoreError::InvalidConfig(
                    "preamp_db must be finite and within -12..=12 dB".to_owned(),
                ),
            );
            return;
        }
        self.apply_replay_gain(request_id, mode, preamp_db);
    }

    pub(super) fn handle_adjust_preamp(&mut self, request_id: RequestId, delta_db: f64) {
        if !delta_db.is_finite() {
            self.emit_error(
                Some(request_id),
                CoreError::InvalidConfig("preamp delta must be finite".to_owned()),
            );
            return;
        }
        let (mode, preamp_db) = self.settings.current().replay_gain();
        let preamp_db = (preamp_db + delta_db).clamp(MIN_PREAMP_DB, MAX_PREAMP_DB);
        self.apply_replay_gain(request_id, mode, preamp_db);
    }

    fn apply_replay_gain(&mut self, request_id: RequestId, mode: ReplayGainMode, preamp_db: f64) {
        if let Err(err) = self
            .settings
            .update(|settings| settings.set_replay_gain(mode, preamp_db))
        {
            self.emit_error(Some(request_id), err);
            return;
        }
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.replay_gain_mode = mode;
            snapshot.playback.preamp_db = preamp_db;
        });
        let snapshot = self.shared.snapshot_arc();
        let playing = self.active_playback.as_ref().map(|active| active.track_id);
        for track_id in playing.into_iter().chain(self.prefetched_track) {
            let _ = self
                .audio
                .set_gain_linear(track_id, track_gain(&snapshot, track_id));
        }
    }

    pub(super) async fn apply_playback_action(
        &mut self,
        action: PlaybackAction,
        state: &ConnectState,
    ) {
        match action {
            PlaybackAction::None => {}
            PlaybackAction::Stop => self.stop_local_playback(HistoryKind::Skip),
            PlaybackAction::Pause => {
                if let Err(err) = self.audio.pause() {
                    self.record_audio_error(err);
                    return;
                }
                if let Some(active) = &mut self.active_playback {
                    active.paused = true;
                }
                self.listen_tracker.mark_paused(self.clock.now_ms());
                self.anchor_local_position();
            }
            PlaybackAction::Resume => {
                if let Err(err) = self.audio.resume() {
                    self.record_audio_error(err);
                    return;
                }
                if let Some(active) = &mut self.active_playback {
                    active.paused = false;
                }
                self.listen_tracker.mark_playing(self.clock.now_ms());
                self.anchor_local_position();
            }
            PlaybackAction::Seek { position_ms } => {
                if let Some(active) = &mut self.active_playback {
                    if self.active_stream.transcoded() {
                        let queue_index = active.queue_index;
                        let track_id = active.track_id;
                        let paused = active.paused;
                        self.load_track_stream(
                            queue_index,
                            track_id,
                            position_ms,
                            paused,
                            true,
                            state,
                        )
                        .await;
                    } else if let Err(err) = self.audio.seek(active.track_id, position_ms) {
                        self.record_audio_error(err);
                    } else {
                        active.position_ms = position_ms;
                        self.last_reported_ms = position_ms;
                        self.shared.update_snapshot(|snapshot| {
                            snapshot.playback.local_position = Some(LocalPosition {
                                position_ms,
                                anchored_at_ms: self.clock.now_ms(),
                            });
                        });
                    }
                }
            }
            PlaybackAction::Load {
                queue_index,
                track_id,
                position_ms,
                paused,
            } => {
                self.load_track_stream(queue_index, track_id, position_ms, paused, false, state)
                    .await;
            }
        }
    }

    async fn load_track_stream(
        &mut self,
        queue_index: usize,
        track_id: Id,
        position_ms: u64,
        paused: bool,
        is_seek_reload: bool,
        state: &ConnectState,
    ) {
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let snapshot = self.shared.snapshot_arc();
        let _ = self.audio.set_volume(state.session.volume);
        let adopted = !is_seek_reload && self.audio.adopt(track_id);
        if adopted {
            self.active_stream = self.prefetched_stream;
            let _ = self
                .audio
                .set_gain_linear(track_id, track_gain(&snapshot, track_id));
        } else {
            let mut source = match self.open_stream(&gateway, track_id, position_ms).await {
                Ok(source) => source,
                Err(err) => {
                    self.record_audio_error(err);
                    return;
                }
            };
            let transcoded = source.transcoded;
            source.gain_linear = track_gain(&snapshot, track_id);
            if let Err(err) = self.audio.load(source) {
                self.record_audio_error(err);
                return;
            }
            self.active_stream = StreamKind::new(transcoded);
            if position_ms > 0 && !transcoded {
                let _ = self.audio.seek(track_id, position_ms);
            }
        }
        if paused {
            let _ = self.audio.pause();
        }

        let now = self.clock.now_ms();
        if !is_seek_reload
            && let Some(prior) = self.listen_tracker.start_track(track_id, now, !paused)
        {
            self.record_completed_history(&prior);
        } else if is_seek_reload {
            if paused {
                self.listen_tracker.mark_paused(now);
            } else {
                self.listen_tracker.mark_playing(now);
            }
        }

        self.active_playback = Some(ActivePlayback {
            queue_index,
            track_id,
            paused,
            position_ms,
            volume: state.session.volume,
        });
        self.prefetched_track = None;
        self.prefetched_stream = StreamKind::Direct;
        self.last_reported_ms = position_ms;
        self.shared.update_snapshot(|snap| {
            snap.playback.last_error = None;
            snap.playback.buffering = false;
            snap.playback.local_position = Some(LocalPosition {
                position_ms,
                anchored_at_ms: now,
            });
        });

        self.maybe_prefetch_next(&state.session).await;
    }

    async fn open_stream(
        &mut self,
        gateway: &Arc<dyn ServerGateway>,
        track_id: Id,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError> {
        let auto = matches!(
            self.shared.snapshot_arc().playback.audio_quality,
            AudioQuality::Auto
        );
        match self.open_stream_planned(gateway, track_id, start_ms).await {
            Err(CoreError::ProfileUnavailable { profile }) => {
                let _ = self.refresh_server_info().await;
                self.reset_quality_to_original(CoreError::ProfileUnavailable { profile });
                self.open_stream_planned(gateway, track_id, start_ms).await
            }
            Err(CoreError::NoCompatibleFormat) if auto => {
                let old_cap = self.auto_max_bitrate();
                if self.refresh_server_info().await.is_ok() && self.auto_max_bitrate() != old_cap {
                    self.open_stream_planned(gateway, track_id, start_ms).await
                } else {
                    Err(CoreError::NoCompatibleFormat)
                }
            }
            other => other,
        }
    }

    async fn open_stream_planned(
        &self,
        gateway: &Arc<dyn ServerGateway>,
        track_id: Id,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError> {
        let snapshot = self.shared.snapshot_arc();
        let plan = self
            .server_info
            .as_ref()
            .map_or(StreamPlan::Original, |info| {
                resolve_stream_plan(&snapshot.playback.audio_quality, info, start_ms)
            });
        match plan {
            StreamPlan::Original => gateway.stream(track_id, 0).await,
            StreamPlan::Transcode { profile, start_ms } => {
                gateway.transcode(track_id, &profile, start_ms).await
            }
            StreamPlan::Negotiated {
                max_bitrate_kbps,
                accept,
                start_ms,
            } => {
                gateway
                    .play_stream(
                        track_id,
                        &claveso_sdk::PlaybackOptions {
                            max_bitrate_kbps: Some(max_bitrate_kbps),
                            accept,
                            start_ms: Some(start_ms),
                        },
                    )
                    .await
            }
        }
    }

    async fn maybe_prefetch_next(&mut self, session: &SessionState) {
        let Some((_, next_track_id)) = next_prefetch_track(session) else {
            return;
        };
        if self.prefetched_track == Some(next_track_id) {
            return;
        }
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let snapshot = self.shared.snapshot_arc();
        let Ok(mut source) = self.open_stream(&gateway, next_track_id, 0).await else {
            return;
        };
        let transcoded = source.transcoded;
        source.gain_linear = track_gain(&snapshot, next_track_id);
        if self.audio.prefetch(source).is_ok() {
            self.prefetched_track = Some(next_track_id);
            self.prefetched_stream = StreamKind::new(transcoded);
        }
    }

    pub(super) async fn on_audio_event(&mut self, event: AudioEvent) {
        match event {
            AudioEvent::Position {
                track_id,
                position_ms,
            } => {
                let Some(active) = &mut self.active_playback else {
                    return;
                };
                if active.track_id != track_id {
                    return;
                }
                active.position_ms = position_ms;
                let queue_index = active.queue_index;
                if should_report_drift(
                    self.last_reported_ms,
                    position_ms,
                    REPORT_DRIFT_THRESHOLD_MS,
                ) {
                    self.last_reported_ms = position_ms;
                    let buffering = self.shared.snapshot_arc().playback.buffering;
                    self.send_connect(
                        None,
                        SessionCommand::PlayerReport {
                            index: queue_index,
                            position_ms,
                            buffering,
                        },
                    )
                    .await;
                }
            }
            AudioEvent::Buffering {
                track_id,
                buffering,
            } => {
                let Some(active) = &self.active_playback else {
                    return;
                };
                if active.track_id != track_id {
                    return;
                }
                let queue_index = active.queue_index;
                let position_ms = active.position_ms;
                if buffering {
                    self.listen_tracker.mark_paused(self.clock.now_ms());
                } else if !active.paused {
                    self.listen_tracker.mark_playing(self.clock.now_ms());
                }
                self.shared.update_snapshot(|snapshot| {
                    snapshot.playback.buffering = buffering;
                });
                self.send_connect(
                    None,
                    SessionCommand::PlayerReport {
                        index: queue_index,
                        position_ms,
                        buffering,
                    },
                )
                .await;
            }
            AudioEvent::TrackEnded { track_id } => self.on_track_ended(track_id).await,
            AudioEvent::ReloadRequired {
                track_id,
                position_ms,
            } => self.reload_track(track_id, position_ms).await,
            AudioEvent::Error { message, .. } => {
                self.record_audio_error(CoreError::Audio(message));
            }
        }
        self.sync_media_controls();
    }

    async fn reload_track(&mut self, track_id: Id, position_ms: u64) {
        let Some(active) = &self.active_playback else {
            return;
        };
        if active.track_id != track_id {
            return;
        }
        let (queue_index, paused) = (active.queue_index, active.paused);
        let Some(connect) = self.active_connect.clone() else {
            return;
        };
        let state = connect.state();
        self.load_track_stream(queue_index, track_id, position_ms, paused, true, &state)
            .await;
    }

    pub(super) async fn on_media_command(&mut self, command: MediaCommand) {
        let session_cmd = match command {
            MediaCommand::Play => SessionCommand::Resume,
            MediaCommand::Pause | MediaCommand::Stop => SessionCommand::Pause,
            MediaCommand::Toggle => toggle_command(self.live_session().0.playback),
            MediaCommand::Next => SessionCommand::Next,
            MediaCommand::Previous => SessionCommand::Previous,
            MediaCommand::Seek { position_ms } => SessionCommand::Seek { position_ms },
        };
        self.send_connect(None, session_cmd).await;
    }

    async fn on_track_ended(&mut self, track_id: Id) {
        let Some(active) = self.active_playback.take() else {
            return;
        };
        if active.track_id != track_id {
            self.active_playback = Some(active);
            return;
        }
        if let Some(mut entry) = self
            .listen_tracker
            .finish(HistoryKind::Play, self.clock.now_ms())
        {
            let duration = track_duration(&self.shared.snapshot_arc(), active.track_id);
            entry.kind = self.listen_kind(entry.kind, entry.listened_ms, duration);
            self.record_completed_history(&entry);
        }
        self.send_connect(
            None,
            SessionCommand::TrackEnded {
                index: active.queue_index,
            },
        )
        .await;
    }

    pub(super) fn stop_local_playback(&mut self, kind: HistoryKind) {
        // Stop output before releasing the device so Connect never sees stale progress.
        let _ = self.audio.stop();
        let track_id = self.active_playback.take().map(|active| active.track_id);
        self.active_stream = StreamKind::Direct;
        self.prefetched_track = None;
        self.prefetched_stream = StreamKind::Direct;
        if let Some(mut entry) = self.listen_tracker.finish(kind, self.clock.now_ms())
            && let Some(profile) = &self.active_profile
        {
            let duration = track_id.and_then(|id| track_duration(&self.shared.snapshot_arc(), id));
            entry.kind = self.listen_kind(entry.kind, entry.listened_ms, duration);
            let _ = self.store.enqueue_history(&profile.id, &entry);
            self.refresh_pending_history_count(&profile.id);
        }
    }

    fn anchor_local_position(&self) {
        let now = self.clock.now_ms();
        let position_ms = self
            .active_playback
            .as_ref()
            .map(|active| active.position_ms)
            .or_else(|| self.shared.snapshot_arc().playback_position_ms(now));
        let Some(position_ms) = position_ms else {
            return;
        };
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.local_position = Some(LocalPosition {
                position_ms,
                anchored_at_ms: now,
            });
        });
    }

    fn listen_kind(
        &self,
        requested: HistoryKind,
        listened_ms: u64,
        duration_ms: Option<u64>,
    ) -> HistoryKind {
        if requested != HistoryKind::Play {
            return requested;
        }
        let Some(rule) = self
            .shared
            .snapshot_arc()
            .listen_rule
            .as_ref()
            .map(|user| user.rule)
        else {
            return requested;
        };
        match duration_ms {
            Some(duration) if duration > 0 && !counts_as_listen(&rule, listened_ms, duration) => {
                HistoryKind::Skip
            }
            _ => requested,
        }
    }

    fn record_audio_error(&mut self, err: CoreError) {
        let _ = self.audio.stop();
        self.active_playback = None;
        self.active_stream = StreamKind::Direct;
        self.prefetched_track = None;
        self.prefetched_stream = StreamKind::Direct;
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.buffering = false;
            snapshot.playback.last_error = Some(err.to_string());
        });
        self.emit_error(None, err);
    }

    pub(super) fn sync_media_controls(&self) {
        let snapshot = self.shared.snapshot_arc();
        let metadata = snapshot.now_playing.track.as_ref().map(|track| {
            let artist = track
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let cover_path = track.album.as_ref().and_then(|album| {
                self.active_profile.as_ref().and_then(|profile| {
                    self.store
                        .get_cover(
                            &profile.id,
                            crate::storage::CoverOwner::Album,
                            album.id,
                            Some(256),
                        )
                        .ok()
                        .flatten()
                        .map(|cached| {
                            let _ = self.store.touch_cover(
                                &profile.id,
                                crate::storage::CoverOwner::Album,
                                album.id,
                                Some(256),
                                self.clock.now_ms(),
                            );
                            cached.path
                        })
                })
            });
            MediaMetadata {
                title: track.title.clone(),
                artist,
                album: track.album.as_ref().map(|a| a.title.clone()),
                duration_ms: u64::try_from(track.duration_ms).ok(),
                cover_path,
            }
        });
        let _ = self.media_controls.set_metadata(metadata.as_ref());

        let position_ms = snapshot
            .playback_position_ms(self.clock.now_ms())
            .unwrap_or(0);
        let playback_state = match snapshot.connect.session.playback {
            Playback::Stopped => MediaPlaybackState::Stopped,
            Playback::Playing { .. } => MediaPlaybackState::Playing { position_ms },
            Playback::Paused { .. } | Playback::Buffering { .. } => {
                MediaPlaybackState::Paused { position_ms }
            }
        };
        let _ = self.media_controls.set_playback(playback_state);
    }
}

fn track_duration(snapshot: &AppSnapshot, track_id: Id) -> Option<u64> {
    snapshot
        .now_playing
        .track
        .as_ref()
        .filter(|track| track.id == track_id)
        .or_else(|| snapshot.queue_tracks.get(&track_id))
        .and_then(|track| u64::try_from(track.duration_ms).ok())
}

fn track_gain(snapshot: &AppSnapshot, track_id: Id) -> f32 {
    compute_replay_gain_linear(
        snapshot.playback.replay_gain_mode,
        snapshot.playback.preamp_db,
        snapshot
            .queue_tracks
            .get(&track_id)
            .and_then(|t| t.replay_gain),
    )
}
