use std::sync::Arc;

use claveso_sdk::protocol::{HistoryKind, Playback, Repeat, SessionCommand, SessionState};
use claveso_sdk::{ConnectState, ConnectStatus as SdkConnectStatus};

use super::CoreActor;
use crate::format::track_duration_ms;
use crate::playback::{reconcile_connect, toggle_command};
use crate::ports::GatewayConnect;
use crate::snapshot::{AuthState, ConnectSnapshot, ConnectStatus};
use crate::{Command, CoreError, RequestId};

impl CoreActor {
    pub(super) async fn handle_connect(&mut self, request_id: Option<RequestId>) {
        let Some(gateway) = self.active_gateway.clone() else {
            self.emit_error(request_id, CoreError::AuthRequired);
            return;
        };
        if let Some(task) = self.connect_task.take() {
            task.abort();
        }
        self.shared.update_snapshot(|snapshot| {
            snapshot.connect.status = ConnectStatus::Connecting;
        });

        match gateway.connect(self.config.player_mode).await {
            Ok(connect) => {
                let connect: Arc<dyn GatewayConnect> = Arc::from(connect);
                let initial_state = connect.state();
                let mut rx = connect.subscribe();
                let tx = self.connect_tx.clone();
                self.active_connect = Some(connect);
                self.connect_task = Some(tokio::spawn(async move {
                    while rx.changed().await.is_ok() {
                        let next = rx.borrow().clone();
                        if tx.send(next).await.is_err() {
                            break;
                        }
                    }
                }));
                self.on_connect_state(initial_state).await;
            }
            Err(err) => {
                self.shared.update_snapshot(|snapshot| {
                    snapshot.connect.status = ConnectStatus::Disconnected;
                });
                self.emit_error(request_id, err);
            }
        }
    }

    pub(super) fn disconnect_session(&mut self) {
        if let Some(task) = self.connect_task.take() {
            task.abort();
        }
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        self.last_queue_fetch = None;
        self.active_connect = None;
        self.stop_local_playback(HistoryKind::Skip);
        self.shared.update_snapshot(|snapshot| {
            snapshot.connect = ConnectSnapshot::default();
            snapshot.playback.is_active_player = false;
            snapshot.playback.buffering = false;
            snapshot.playback.local_position = None;
        });
    }

    pub(super) fn reset_signed_out(&self) {
        self.shared.update_snapshot(|snapshot| {
            snapshot.auth = AuthState::SignedOut;
            snapshot.listen_rule = None;
            snapshot.connect = ConnectSnapshot::default();
            snapshot.now_playing.track = None;
            snapshot.now_playing.lyrics = None;
            snapshot.now_playing.waveform = None;
            snapshot.playback.is_active_player = false;
            snapshot.playback.buffering = false;
            snapshot.playback.local_position = None;
        });
    }

    pub(super) async fn on_connect_state(&mut self, state: ConnectState) {
        let is_active =
            self.config.player_mode && state.session.active_device == Some(state.device_id);
        let server_now_ms = self.server_now_ms(state.clock_offset_ms);
        let current_track_id = state
            .session
            .playback
            .index()
            .and_then(|idx| state.session.queue.get(idx).copied());

        self.shared.update_snapshot(|snapshot| {
            snapshot.connect = ConnectSnapshot {
                status: map_connect_status(state.status),
                device_id: Some(state.device_id),
                session: state.session.clone(),
                devices: Arc::new(state.devices.clone()),
                invitations: state.invitations.clone(),
                clock_offset_ms: state.clock_offset_ms,
            };
            if let AuthState::SignedIn { device_id, .. } = &mut snapshot.auth {
                *device_id = Some(state.device_id);
            }
            snapshot.playback.is_active_player = is_active;
            if !is_active || matches!(state.session.playback, Playback::Stopped) {
                snapshot.playback.local_position = None;
                snapshot.playback.buffering = false;
            }
        });

        self.resolve_priority_tracks(&state.session, current_track_id)
            .await;
        if let Some(track_id) = current_track_id {
            self.sync_now_playing(track_id);
        } else {
            self.shared.update_snapshot(|snapshot| {
                snapshot.now_playing.track = None;
                snapshot.now_playing.lyrics = None;
                snapshot.now_playing.waveform = None;
            });
        }

        if is_active
            && self
                .active_playback
                .as_ref()
                .is_none_or(|p| p.volume != state.session.volume)
        {
            let _ = self.audio.set_volume(state.session.volume);
            if let Some(active) = &mut self.active_playback {
                active.volume = state.session.volume;
            }
        }

        let action = reconcile_connect(
            self.active_playback.as_ref(),
            &state,
            self.config.player_mode,
            server_now_ms,
        );
        self.apply_playback_action(action, &state).await;
        self.spawn_remaining_queue_fetch(&state.session.queue);
        self.sync_media_controls();
    }

    // Each send waits for its echo, so relative commands use live Connect state and compound.
    pub(super) fn live_session(&self) -> (SessionState, i64) {
        if let Some(connect) = &self.active_connect {
            let state = connect.state();
            return (state.session, self.server_now_ms(state.clock_offset_ms));
        }
        let snapshot = self.shared.snapshot_arc();
        let now = self.server_now_ms(snapshot.connect.clock_offset_ms);
        (snapshot.connect.session.clone(), now)
    }

    fn server_now_ms(&self, clock_offset_ms: i64) -> i64 {
        self.clock.now_ms().saturating_add(clock_offset_ms)
    }

    pub(super) fn to_session_command(&self, command: &Command) -> Option<SessionCommand> {
        match command {
            Command::PlayQueue {
                tracks,
                start_index,
            } => Some(SessionCommand::PlayQueue {
                tracks: tracks.clone(),
                start_index: *start_index,
            }),
            Command::Resume => Some(SessionCommand::Resume),
            Command::Pause => Some(SessionCommand::Pause),
            Command::TogglePlayPause => Some(toggle_command(self.live_session().0.playback)),
            Command::Seek { position_ms } => Some(SessionCommand::Seek {
                position_ms: *position_ms,
            }),
            Command::SeekBy { delta_ms } => {
                let (session, now) = self.live_session();
                let current = session.playback.position_at(now)?;
                let target = current.saturating_add_signed(*delta_ms);
                let duration = self
                    .shared
                    .snapshot_arc()
                    .now_playing
                    .track
                    .as_ref()
                    .map_or(0, track_duration_ms);
                Some(SessionCommand::Seek {
                    position_ms: if duration > 0 {
                        target.min(duration)
                    } else {
                        target
                    },
                })
            }
            Command::AdjustVolume { delta } => {
                let volume = self.live_session().0.volume;
                Some(SessionCommand::SetVolume {
                    volume: volume.saturating_add_signed(*delta).min(100),
                })
            }
            Command::ToggleShuffle => Some(SessionCommand::SetShuffle {
                enabled: self.live_session().0.shuffle.is_none(),
            }),
            Command::CycleRepeat => Some(SessionCommand::SetRepeat {
                repeat: match self.live_session().0.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                },
            }),
            Command::Next => Some(SessionCommand::Next),
            Command::Previous => Some(SessionCommand::Previous),
            Command::SkipTo { index } => Some(SessionCommand::SkipTo { index: *index }),
            Command::Enqueue { tracks } => Some(SessionCommand::Enqueue {
                tracks: tracks.clone(),
            }),
            Command::RemoveFromQueue { index } => Some(SessionCommand::Remove { index: *index }),
            Command::SetVolume { volume } => Some(SessionCommand::SetVolume { volume: *volume }),
            Command::SetShuffle { enabled } => {
                Some(SessionCommand::SetShuffle { enabled: *enabled })
            }
            Command::SetRepeat { repeat } => Some(SessionCommand::SetRepeat { repeat: *repeat }),
            Command::TransferTo { device_id } => Some(SessionCommand::TransferTo {
                device_id: *device_id,
            }),
            _ => None,
        }
    }

    pub(super) async fn send_connect(
        &self,
        request_id: Option<RequestId>,
        command: SessionCommand,
    ) {
        let Some(connect) = &self.active_connect else {
            self.emit_error(
                request_id,
                CoreError::Disconnected("not connected to Connect session".to_owned()),
            );
            return;
        };
        let needs_active_player = matches!(
            command,
            SessionCommand::PlayQueue { .. } | SessionCommand::Resume
        );
        if needs_active_player && self.config.player_mode {
            let state = connect.state();
            if state.session.active_device.is_none()
                && let Err(err) = connect
                    .send(SessionCommand::TransferTo {
                        device_id: state.device_id,
                    })
                    .await
            {
                self.emit_error(request_id, err);
                return;
            }
        }
        if let Err(err) = connect.send(command).await {
            self.emit_error(request_id, err);
        }
    }
}

const fn map_connect_status(status: SdkConnectStatus) -> ConnectStatus {
    match status {
        SdkConnectStatus::Connected => ConnectStatus::Connected,
        SdkConnectStatus::Reconnecting => ConnectStatus::Reconnecting,
        SdkConnectStatus::Closed => ConnectStatus::Closed,
    }
}
