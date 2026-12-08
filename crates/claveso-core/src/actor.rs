use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use claveso_sdk::protocol::{
    HistoryKind, Id, Playback, PlaylistDetail, Repeat, ServerInfo, SessionCommand, SessionState,
    Track, limits::MAX_HISTORY_BATCH,
};
use claveso_sdk::{ConnectState, ConnectStatus as SdkConnectStatus};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::config::{CoreConfig, ProfileId, ServerProfile};
use crate::gateway::GatewayFactory;
use crate::handle::{Envelope, SharedState};
use crate::history::ListenTracker;
use crate::playback::{
    ActivePlayback, PlaybackAction, REPORT_DRIFT_THRESHOLD_MS, StreamPlan,
    compute_replay_gain_linear, next_prefetch_track, reconcile_connect, resolve_stream_plan,
    should_report_drift,
};
use crate::ports::{
    AudioBackend, AudioEvent, GatewayConnect, MediaCommand, MediaControls, MediaMetadata,
    MediaPlaybackState, PlatformAdapters, SecretKey, SecretStore, ServerGateway,
};
use crate::snapshot::{AuthState, ConnectSnapshot, ConnectStatus, LocalPosition};
use crate::storage::LocalStore;
use crate::{Command, CoreError, Event, RequestId};

const HISTORY_FLUSH_INTERVAL: Duration = Duration::from_secs(30);
const INTERNAL_CHANNEL_CAPACITY: usize = 64;

pub(crate) struct CoreActor {
    config: CoreConfig,
    shared: Arc<SharedState>,
    store: LocalStore,
    audio: Arc<dyn AudioBackend>,
    secrets: Arc<dyn SecretStore>,
    media_controls: Arc<dyn MediaControls>,
    gateway_factory: Arc<dyn GatewayFactory>,
    active_profile: Option<ServerProfile>,
    active_gateway: Option<Arc<dyn ServerGateway>>,
    active_connect: Option<Arc<dyn GatewayConnect>>,
    connect_task: Option<JoinHandle<()>>,
    connect_tx: mpsc::Sender<ConnectState>,
    queue_fetch_task: Option<JoinHandle<()>>,
    tracks_tx: mpsc::Sender<Vec<Track>>,
    server_info: Option<ServerInfo>,
    active_playback: Option<ActivePlayback>,
    prefetched_track: Option<Id>,
    playlist_revisions: HashMap<Id, i64>,
    last_reported_ms: u64,
    listen_tracker: ListenTracker,
}

impl CoreActor {
    pub(crate) fn spawn(
        runtime: &tokio::runtime::Runtime,
        config: CoreConfig,
        adapters: PlatformAdapters,
        store: LocalStore,
        shared: Arc<SharedState>,
        cmd_rx: mpsc::Receiver<Envelope>,
        shutdown_rx: watch::Receiver<bool>,
    ) {
        let (audio_tx, audio_rx) = mpsc::channel(INTERNAL_CHANNEL_CAPACITY);
        adapters.audio.set_event_sink(Arc::new(move |event| {
            let _ = audio_tx.try_send(event);
        }));

        let (media_tx, media_rx) = mpsc::channel(INTERNAL_CHANNEL_CAPACITY);
        adapters
            .media_controls
            .set_command_sink(Arc::new(move |cmd| {
                let _ = media_tx.try_send(cmd);
            }));

        let (connect_tx, connect_rx) = mpsc::channel(INTERNAL_CHANNEL_CAPACITY);
        let (tracks_tx, tracks_rx) = mpsc::channel(INTERNAL_CHANNEL_CAPACITY);
        let actor = Self {
            config,
            shared,
            store,
            audio: adapters.audio,
            secrets: adapters.secrets,
            media_controls: adapters.media_controls,
            gateway_factory: adapters.gateway_factory,
            active_profile: None,
            active_gateway: None,
            active_connect: None,
            connect_task: None,
            connect_tx,
            queue_fetch_task: None,
            tracks_tx,
            server_info: None,
            active_playback: None,
            prefetched_track: None,
            playlist_revisions: HashMap::new(),
            last_reported_ms: 0,
            listen_tracker: ListenTracker::default(),
        };

        runtime.spawn(actor.run(
            cmd_rx,
            shutdown_rx,
            connect_rx,
            audio_rx,
            media_rx,
            tracks_rx,
        ));
    }

    async fn run(
        mut self,
        mut cmd_rx: mpsc::Receiver<Envelope>,
        mut shutdown_rx: watch::Receiver<bool>,
        mut connect_rx: mpsc::Receiver<ConnectState>,
        mut audio_rx: mpsc::Receiver<AudioEvent>,
        mut media_rx: mpsc::Receiver<MediaCommand>,
        mut tracks_rx: mpsc::Receiver<Vec<Track>>,
    ) {
        self.restore_initial_profiles().await;
        let mut history_tick = tokio::time::interval(HISTORY_FLUSH_INTERVAL);
        history_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        history_tick.tick().await;

        loop {
            tokio::select! {
                biased;
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                envelope = cmd_rx.recv() => {
                    let Some(Envelope { request_id, command }) = envelope else {
                        break;
                    };
                    debug!(?request_id, ?command, "dispatching command");
                    self.handle_command(request_id, command).await;
                }
                Some(connect_state) = connect_rx.recv() => {
                    self.on_connect_state(connect_state).await;
                }
                Some(audio_event) = audio_rx.recv() => {
                    self.on_audio_event(audio_event).await;
                }
                Some(media_cmd) = media_rx.recv() => {
                    self.on_media_command(media_cmd).await;
                }
                Some(tracks) = tracks_rx.recv() => {
                    self.cache_tracks(&tracks);
                }
                _ = history_tick.tick() => {
                    self.flush_history(false).await;
                }
            }
        }
        self.teardown();
    }

    async fn restore_initial_profiles(&mut self) {
        if let Some(profile_id) = self.shared.snapshot_arc().active_profile_id.clone() {
            self.activate_profile(None, &profile_id).await;
        }
    }

    fn teardown(&mut self) {
        if let Some(task) = self.connect_task.take() {
            task.abort();
        }
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        self.active_connect = None;
        if let Some(entry) = self.listen_tracker.finish(HistoryKind::Skip, now_unix_ms())
            && let Some(profile) = &self.active_profile
        {
            let _ = self.store.enqueue_history(&profile.id, &entry);
        }
        let _ = self.audio.stop();
        let _ = self
            .media_controls
            .set_playback(MediaPlaybackState::Stopped);
        let _ = self.media_controls.set_metadata(None);
    }

    async fn handle_command(&mut self, request_id: RequestId, command: Command) {
        match command {
            Command::SelectProfile { profile_id } => {
                self.activate_profile(Some(request_id), &profile_id).await;
            }
            Command::SignIn {
                profile_id,
                label,
                base_url,
                username,
                password,
                device_name,
            } => {
                self.handle_sign_in(
                    request_id,
                    profile_id,
                    label,
                    base_url,
                    username,
                    password.expose(),
                    device_name,
                )
                .await;
            }
            Command::SignOut => self.handle_sign_out(request_id).await,
            Command::RemoveProfile { profile_id } => {
                self.handle_remove_profile(request_id, &profile_id).await;
            }
            Command::Connect => self.handle_connect(Some(request_id)).await,
            Command::Disconnect => self.disconnect_session(),
            Command::SetAudioQuality { quality } => {
                self.shared.update_snapshot(|snapshot| {
                    snapshot.playback.audio_quality = quality;
                });
            }
            Command::SetReplayGain { mode, preamp_db } => {
                self.handle_set_replay_gain(request_id, mode, preamp_db);
            }
            Command::FlushHistory => self.flush_history(true).await,
            other => {
                self.handle_authed_command(request_id, other).await;
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "maps fields directly from Command::SignIn"
    )]
    async fn handle_sign_in(
        &mut self,
        request_id: RequestId,
        profile_id: ProfileId,
        label: String,
        base_url: String,
        username: String,
        password: &str,
        device_name: Option<String>,
    ) {
        self.disconnect_session();
        self.shared.update_snapshot(|snapshot| {
            snapshot.auth = AuthState::SigningIn {
                profile_id: profile_id.clone(),
            };
        });

        let gateway = match self.gateway_factory.build(&base_url, None) {
            Ok(gw) => gw,
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(Some(request_id), err);
                return;
            }
        };

        let server_info = match gateway.info().await {
            Ok(info) => info,
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(Some(request_id), err);
                return;
            }
        };

        let device_name = device_name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.config.device_name.clone());

        let sign_in = match gateway.sign_in(&username, password, &device_name).await {
            Ok(resp) => resp,
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(Some(request_id), err);
                return;
            }
        };

        let authed_gateway = match self.gateway_factory.build(&base_url, Some(&sign_in.token)) {
            Ok(gw) => gw,
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(Some(request_id), err);
                return;
            }
        };

        let secret_key = SecretKey::new(profile_id.clone(), self.config.client_flavor);
        if let Err(err) = self.secrets.set(&secret_key, &sign_in.token) {
            self.reset_signed_out();
            self.emit_error(Some(request_id), err);
            return;
        }

        let profile = ServerProfile {
            id: profile_id.clone(),
            label,
            base_url,
            username: sign_in.user.username.clone(),
        };
        if let Err(err) = self.store.upsert_profile(&profile, true) {
            let _ = self.secrets.delete(&secret_key);
            self.reset_signed_out();
            self.emit_error(Some(request_id), err);
            return;
        }

        self.active_profile = Some(profile);
        self.active_gateway = Some(authed_gateway);
        self.playlist_revisions.clear();
        self.server_info = Some(server_info.clone());

        let (profiles, _) = self.store.list_profiles().unwrap_or_default();
        let pending = self
            .store
            .pending_history_count(Some(&profile_id))
            .unwrap_or(0);
        self.shared.update_snapshot(|snapshot| {
            snapshot.profiles = Arc::new(profiles);
            snapshot.active_profile_id = Some(profile_id.clone());
            snapshot.pending_history_count = pending;
            snapshot.auth = AuthState::SignedIn {
                profile_id,
                user: sign_in.user,
                device_id: Some(sign_in.device_id),
                server_info: Box::new(server_info),
            };
        });

        self.shared.emit(&Event::SignedIn { request_id });
        self.handle_connect(Some(request_id)).await;
        self.flush_history(false).await;
    }

    async fn activate_profile(&mut self, request_id: Option<RequestId>, profile_id: &ProfileId) {
        self.disconnect_session();
        let Ok((profiles, _)) = self.store.list_profiles() else {
            return;
        };
        let Some(profile) = profiles.iter().find(|p| p.id == *profile_id).cloned() else {
            self.emit_error(
                request_id,
                CoreError::NotFound(format!("profile {profile_id} not found")),
            );
            return;
        };
        let _ = self.store.set_active_profile(profile_id);
        let pending = self
            .store
            .pending_history_count(Some(profile_id))
            .unwrap_or(0);
        self.shared.update_snapshot(|snapshot| {
            snapshot.active_profile_id = Some(profile_id.clone());
            snapshot.pending_history_count = pending;
            snapshot.auth = AuthState::SigningIn {
                profile_id: profile_id.clone(),
            };
        });

        let key = SecretKey::new(profile_id.clone(), self.config.client_flavor);
        let token = match self.secrets.get(&key) {
            Ok(Some(token)) => token,
            Ok(None) => {
                self.reset_signed_out();
                if request_id.is_some() {
                    self.emit_error(request_id, CoreError::AuthRequired);
                }
                return;
            }
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(request_id, err);
                return;
            }
        };

        let gateway = match self.gateway_factory.build(&profile.base_url, Some(&token)) {
            Ok(gw) => gw,
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(request_id, err);
                return;
            }
        };

        let (user, server_info) = match tokio::try_join!(gateway.me(), gateway.info()) {
            Ok(pair) => pair,
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(request_id, err);
                return;
            }
        };

        self.active_profile = Some(profile);
        self.active_gateway = Some(gateway);
        self.playlist_revisions.clear();
        self.server_info = Some(server_info.clone());

        self.shared.update_snapshot(|snapshot| {
            snapshot.auth = AuthState::SignedIn {
                profile_id: profile_id.clone(),
                user,
                device_id: None,
                server_info: Box::new(server_info),
            };
        });

        self.handle_connect(request_id).await;
        self.flush_history(false).await;
    }

    async fn handle_sign_out(&mut self, request_id: RequestId) {
        self.disconnect_session();
        if let Some(gateway) = self.active_gateway.take()
            && let Err(err) = gateway.sign_out().await
        {
            warn!(%err, "server sign-out failed; clearing local token anyway");
        }
        if let Some(profile) = self.active_profile.take() {
            let key = SecretKey::new(profile.id, self.config.client_flavor);
            if let Err(err) = self.secrets.delete(&key) {
                self.emit_error(Some(request_id), err);
            }
        }
        self.server_info = None;
        self.playlist_revisions.clear();
        self.reset_signed_out();
    }

    async fn handle_remove_profile(&mut self, request_id: RequestId, profile_id: &ProfileId) {
        let removing_active = self
            .active_profile
            .as_ref()
            .is_some_and(|active| active.id == *profile_id);
        if removing_active {
            self.handle_sign_out(request_id).await;
        } else {
            let key = SecretKey::new(profile_id.clone(), self.config.client_flavor);
            let _ = self.secrets.delete(&key);
        }
        if let Err(err) = self.store.remove_profile(profile_id) {
            self.emit_error(Some(request_id), err);
            return;
        }
        let (profiles, active_id) = self.store.list_profiles().unwrap_or_default();
        self.shared.update_snapshot(|snapshot| {
            snapshot.profiles = Arc::new(profiles);
            snapshot.active_profile_id = active_id;
        });
    }

    async fn handle_connect(&mut self, request_id: Option<RequestId>) {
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

    fn disconnect_session(&mut self) {
        if let Some(task) = self.connect_task.take() {
            task.abort();
        }
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        self.active_connect = None;
        self.stop_local_playback(HistoryKind::Skip);
        self.shared.update_snapshot(|snapshot| {
            snapshot.connect = ConnectSnapshot::default();
            snapshot.playback.is_active_player = false;
            snapshot.playback.buffering = false;
            snapshot.playback.local_position = None;
        });
    }

    fn reset_signed_out(&self) {
        self.shared.update_snapshot(|snapshot| {
            snapshot.auth = AuthState::SignedOut;
            snapshot.connect = ConnectSnapshot::default();
            snapshot.now_playing.track = None;
            snapshot.now_playing.lyrics = None;
            snapshot.playback.is_active_player = false;
            snapshot.playback.buffering = false;
            snapshot.playback.local_position = None;
        });
    }

    fn handle_set_replay_gain(
        &self,
        request_id: RequestId,
        mode: crate::ReplayGainMode,
        preamp_db: f64,
    ) {
        if !preamp_db.is_finite() {
            self.emit_error(
                Some(request_id),
                CoreError::InvalidConfig("preamp_db must be finite".to_owned()),
            );
            return;
        }
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.replay_gain_mode = mode;
            snapshot.playback.preamp_db = preamp_db;
        });
        let rg = self
            .shared
            .snapshot_arc()
            .now_playing
            .track
            .as_ref()
            .and_then(|track| track.replay_gain);
        let gain = compute_replay_gain_linear(mode, preamp_db, rg);
        let _ = self.audio.set_gain_linear(gain);
    }

    async fn handle_authed_command(&mut self, request_id: RequestId, command: Command) {
        let Some(gateway) = self.active_gateway.clone() else {
            self.emit_error(Some(request_id), CoreError::AuthRequired);
            return;
        };

        if let Some(session_cmd) = self.to_session_command(&command) {
            self.send_connect(Some(request_id), session_cmd).await;
            return;
        }

        match command {
            Command::PlayAlbum {
                album_id,
                start_index,
            } => match gateway.album(album_id).await {
                Ok(detail) => {
                    self.cache_tracks(&detail.tracks);
                    let tracks = detail.tracks.iter().map(|t| t.id).collect();
                    self.send_connect(
                        Some(request_id),
                        SessionCommand::PlayQueue {
                            tracks,
                            start_index,
                        },
                    )
                    .await;
                }
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::PlayPlaylist {
                playlist_id,
                start_index,
            } => match gateway.playlist(playlist_id).await {
                Ok(detail) => {
                    let playable = detail
                        .entries
                        .get(start_index)
                        .is_some_and(|entry| entry.track.is_some());
                    if !playable {
                        self.emit_error(
                            Some(request_id),
                            CoreError::NotFound("playlist entry is unavailable".to_owned()),
                        );
                        return;
                    }
                    // Unavailable entries are skipped, so the queue index counts only playable ones.
                    let start_index = detail.entries[..start_index]
                        .iter()
                        .filter(|entry| entry.track.is_some())
                        .count();
                    let tracks_meta: Vec<Track> = detail
                        .entries
                        .iter()
                        .filter_map(|entry| entry.track.clone())
                        .collect();
                    self.cache_tracks(&tracks_meta);
                    let tracks = tracks_meta.iter().map(|t| t.id).collect();
                    self.send_connect(
                        Some(request_id),
                        SessionCommand::PlayQueue {
                            tracks,
                            start_index,
                        },
                    )
                    .await;
                }
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::LoadPlaylists { .. }
            | Command::LoadPlaylist { .. }
            | Command::CreatePlaylist { .. }
            | Command::RenamePlaylist { .. }
            | Command::DeletePlaylist { .. }
            | Command::AddToPlaylist { .. }
            | Command::RemoveFromPlaylist { .. }
            | Command::MoveInPlaylist { .. } => {
                self.handle_playlist_command(request_id, &gateway, command)
                    .await;
            }
            other => {
                self.handle_catalog_command(request_id, &gateway, other)
                    .await;
            }
        }
    }

    // Each send waits for its echo, so relative commands use live Connect state and compound.
    fn live_session(&self) -> (SessionState, i64) {
        if let Some(connect) = &self.active_connect {
            let state = connect.state();
            let now = state.server_now_ms();
            return (state.session, now);
        }
        let snapshot = self.shared.snapshot_arc();
        let now = now_unix_ms().saturating_add(snapshot.connect.clock_offset_ms);
        (snapshot.connect.session.clone(), now)
    }

    fn to_session_command(&self, command: &Command) -> Option<SessionCommand> {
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
                    .map_or(0, crate::format::track_duration_ms);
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

    async fn handle_catalog_command(
        &mut self,
        request_id: RequestId,
        gateway: &Arc<dyn ServerGateway>,
        command: Command,
    ) {
        match command {
            Command::LoadArtists { query } => match gateway.artists(&query).await {
                Ok(page) => self.shared.emit(&Event::ArtistsLoaded { request_id, page }),
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::LoadArtist { id } => match gateway.artist(id).await {
                Ok(detail) => {
                    self.store_cached("artist", &id.to_string(), &detail);
                    self.shared.emit(&Event::ArtistLoaded {
                        request_id,
                        detail: Box::new(detail),
                    });
                }
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::LoadAlbums { query } => match gateway.albums(&query).await {
                Ok(page) => self.shared.emit(&Event::AlbumsLoaded { request_id, page }),
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::LoadAlbum { id } => match gateway.album(id).await {
                Ok(detail) => {
                    self.cache_tracks(&detail.tracks);
                    self.store_cached("album", &id.to_string(), &detail);
                    self.shared.emit(&Event::AlbumLoaded {
                        request_id,
                        detail: Box::new(detail),
                    });
                }
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::LoadTrack { id } => match gateway.track(id).await {
                Ok(track) => {
                    self.cache_tracks(std::slice::from_ref(&track));
                    self.shared.emit(&Event::TrackLoaded {
                        request_id,
                        track: Box::new(track),
                    });
                }
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::Search { query } => {
                let query_text = query.q.clone();
                match gateway.search(&query).await {
                    Ok(results) => {
                        self.cache_tracks(&results.tracks);
                        self.shared.emit(&Event::SearchCompleted {
                            request_id,
                            query: query_text,
                            results: Box::new(results),
                        });
                    }
                    Err(err) => self.emit_error(Some(request_id), err),
                }
            }
            Command::LoadCover { album_id, size } => {
                match self.resolve_cover(gateway, album_id, size).await {
                    Ok(path) => self.shared.emit(&Event::CoverReady {
                        request_id,
                        album_id,
                        size,
                        path,
                    }),
                    Err(err) => self.emit_error(Some(request_id), err),
                }
            }
            Command::LoadLyrics { track_id } => match gateway.lyrics(track_id).await {
                Ok(lyrics) => {
                    let is_current = self
                        .shared
                        .snapshot_arc()
                        .now_playing
                        .track
                        .as_ref()
                        .is_some_and(|t| t.id == track_id);
                    if is_current {
                        self.shared.update_snapshot(|snapshot| {
                            snapshot.now_playing.lyrics.clone_from(&lyrics);
                        });
                    }
                    self.shared.emit(&Event::LyricsLoaded {
                        request_id,
                        track_id,
                        lyrics,
                    });
                }
                Err(err) => self.emit_error(Some(request_id), err),
            },
            Command::LoadHistory { query } => match gateway.history(&query).await {
                Ok(page) => self.shared.emit(&Event::HistoryLoaded { request_id, page }),
                Err(err) => self.emit_error(Some(request_id), err),
            },
            _ => {}
        }
    }

    async fn handle_playlist_command(
        &mut self,
        request_id: RequestId,
        gateway: &Arc<dyn ServerGateway>,
        command: Command,
    ) {
        let command_playlist_id = match &command {
            Command::RenamePlaylist { id, .. }
            | Command::AddToPlaylist { id, .. }
            | Command::RemoveFromPlaylist { id, .. }
            | Command::MoveInPlaylist { id, .. } => Some(*id),
            _ => None,
        };
        let result = match command {
            Command::LoadPlaylists { query } => match gateway.playlists(&query).await {
                Ok(page) => {
                    self.shared
                        .emit(&Event::PlaylistsLoaded { request_id, page });
                    return;
                }
                Err(err) => Err(err),
            },
            Command::LoadPlaylist { id } => match gateway.playlist(id).await {
                Ok(detail) => {
                    self.emit_playlist_loaded(request_id, detail);
                    return;
                }
                Err(err) => Err(err),
            },
            Command::CreatePlaylist { name, tracks } => {
                gateway.create_playlist(&name, &tracks).await
            }
            Command::DeletePlaylist { id } => match gateway.delete_playlist(id).await {
                Ok(()) => {
                    self.playlist_revisions.remove(&id);
                    self.shared.emit(&Event::PlaylistDeleted { request_id, id });
                    return;
                }
                Err(err) => Err(err),
            },
            Command::RenamePlaylist { id, name } => {
                self.edit_playlist(gateway, id, PlaylistEdit::Rename(name))
                    .await
            }
            Command::AddToPlaylist { id, tracks } => {
                self.edit_playlist(gateway, id, PlaylistEdit::Add(tracks))
                    .await
            }
            Command::RemoveFromPlaylist { id, position } => {
                self.edit_playlist(gateway, id, PlaylistEdit::Remove(position))
                    .await
            }
            Command::MoveInPlaylist { id, from, to } => {
                self.edit_playlist(gateway, id, PlaylistEdit::Move { from, to })
                    .await
            }
            _ => return,
        };
        match result {
            Ok(detail) => {
                self.playlist_revisions
                    .insert(detail.playlist.id, detail.playlist.revision);
                self.shared.emit(&Event::PlaylistUpdated {
                    request_id,
                    detail: Box::new(detail),
                });
            }
            Err(CoreError::Conflict) => {
                if let Some(id) = command_playlist_id
                    && let Ok(detail) = gateway.playlist(id).await
                {
                    self.emit_playlist_loaded(request_id, detail);
                }
                self.emit_error(Some(request_id), CoreError::Conflict);
            }
            Err(err) => self.emit_error(Some(request_id), err),
        }
    }

    fn emit_playlist_loaded(&mut self, request_id: RequestId, detail: PlaylistDetail) {
        self.playlist_revisions
            .insert(detail.playlist.id, detail.playlist.revision);
        let tracks: Vec<Track> = detail
            .entries
            .iter()
            .filter_map(|e| e.track.clone())
            .collect();
        self.cache_tracks(&tracks);
        self.shared.emit(&Event::PlaylistLoaded {
            request_id,
            detail: Box::new(detail),
        });
    }

    // Only revisions whose entries reached the frontend are kept, so positional edits match what the user saw.
    async fn edit_playlist(
        &self,
        gateway: &Arc<dyn ServerGateway>,
        id: Id,
        edit: PlaylistEdit,
    ) -> Result<PlaylistDetail, CoreError> {
        let revision = match (self.playlist_revisions.get(&id), &edit) {
            (Some(&revision), _) => revision,
            (None, PlaylistEdit::Rename(_) | PlaylistEdit::Add(_)) => {
                gateway.playlist(id).await?.playlist.revision
            }
            (None, PlaylistEdit::Remove(_) | PlaylistEdit::Move { .. }) => {
                return Err(CoreError::Conflict);
            }
        };
        match edit {
            PlaylistEdit::Rename(name) => gateway.rename_playlist(id, revision, &name).await,
            PlaylistEdit::Add(tracks) => gateway.add_to_playlist(id, revision, &tracks).await,
            PlaylistEdit::Remove(position) => {
                gateway.remove_from_playlist(id, revision, position).await
            }
            PlaylistEdit::Move { from, to } => {
                gateway.move_in_playlist(id, revision, from, to).await
            }
        }
    }

    async fn on_connect_state(&mut self, state: ConnectState) {
        let is_active =
            self.config.player_mode && state.session.active_device == Some(state.device_id);
        let server_now_ms = state.server_now_ms();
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
            self.sync_now_playing(track_id).await;
        } else {
            self.shared.update_snapshot(|snapshot| {
                snapshot.now_playing.track = None;
                snapshot.now_playing.lyrics = None;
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

    async fn apply_playback_action(&mut self, action: PlaybackAction, state: &ConnectState) {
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
                self.listen_tracker.mark_paused(now_unix_ms());
            }
            PlaybackAction::Resume => {
                if let Err(err) = self.audio.resume() {
                    self.record_audio_error(err);
                    return;
                }
                if let Some(active) = &mut self.active_playback {
                    active.paused = false;
                }
                self.listen_tracker.mark_playing(now_unix_ms());
            }
            PlaybackAction::Seek { position_ms } => {
                if let Some(active) = &mut self.active_playback {
                    let is_transcode = matches!(
                        self.shared.snapshot_arc().playback.audio_quality,
                        crate::AudioQuality::Transcode { .. }
                    );
                    if is_transcode {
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
                    } else if let Err(err) = self.audio.seek(position_ms) {
                        self.record_audio_error(err);
                    } else {
                        active.position_ms = position_ms;
                        self.last_reported_ms = position_ms;
                        self.shared.update_snapshot(|snapshot| {
                            snapshot.playback.local_position = Some(LocalPosition {
                                position_ms,
                                anchored_at_ms: now_unix_ms(),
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
        let rg = snapshot
            .queue_tracks
            .get(&track_id)
            .and_then(|t| t.replay_gain);
        let gain = compute_replay_gain_linear(
            snapshot.playback.replay_gain_mode,
            snapshot.playback.preamp_db,
            rg,
        );
        let plan = self
            .server_info
            .as_ref()
            .map_or(StreamPlan::Original { offset_bytes: 0 }, |info| {
                resolve_stream_plan(&snapshot.playback.audio_quality, info, position_ms)
            });

        let stream_result = match plan {
            StreamPlan::Original { offset_bytes } => gateway.stream(track_id, offset_bytes).await,
            StreamPlan::Transcode { profile, start_ms } => {
                gateway.transcode(track_id, &profile, start_ms).await
            }
        };
        let mut source = match stream_result {
            Ok(src) => src,
            Err(err) => {
                self.record_audio_error(err);
                return;
            }
        };
        source.replay_gain = rg;

        let _ = self.audio.set_volume(state.session.volume);
        let _ = self.audio.set_gain_linear(gain);
        if let Err(err) = self.audio.load(source) {
            self.record_audio_error(err);
            return;
        }
        if position_ms > 0
            && matches!(
                snapshot.playback.audio_quality,
                crate::AudioQuality::Original
            )
        {
            let _ = self.audio.seek(position_ms);
        }
        if paused {
            let _ = self.audio.pause();
        }

        let now = now_unix_ms();
        if !is_seek_reload
            && let Some(prior) = self.listen_tracker.start_track(track_id, now, !paused)
        {
            self.record_completed_history(prior).await;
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
        self.last_reported_ms = position_ms;
        self.shared.update_snapshot(|snap| {
            snap.playback.last_error = None;
            snap.playback.local_position = Some(LocalPosition {
                position_ms,
                anchored_at_ms: now,
            });
        });

        self.maybe_prefetch_next(&state.session).await;
    }

    async fn maybe_prefetch_next(&mut self, session: &claveso_sdk::protocol::SessionState) {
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
        let plan = self
            .server_info
            .as_ref()
            .map_or(StreamPlan::Original { offset_bytes: 0 }, |info| {
                resolve_stream_plan(&snapshot.playback.audio_quality, info, 0)
            });
        let source = match plan {
            StreamPlan::Original { offset_bytes } => {
                gateway.stream(next_track_id, offset_bytes).await
            }
            StreamPlan::Transcode { profile, start_ms } => {
                gateway.transcode(next_track_id, &profile, start_ms).await
            }
        };
        if let Ok(mut source) = source {
            source.replay_gain = snapshot
                .queue_tracks
                .get(&next_track_id)
                .and_then(|t| t.replay_gain);
            if self.audio.prefetch(source).is_ok() {
                self.prefetched_track = Some(next_track_id);
            }
        }
    }

    async fn on_audio_event(&mut self, event: AudioEvent) {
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
                let now = now_unix_ms();
                self.shared.update_snapshot(|snapshot| {
                    snapshot.playback.local_position = Some(LocalPosition {
                        position_ms,
                        anchored_at_ms: now,
                    });
                });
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
                    self.listen_tracker.mark_paused(now_unix_ms());
                } else if !active.paused {
                    self.listen_tracker.mark_playing(now_unix_ms());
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
            AudioEvent::TrackEnded { track_id } => {
                let Some(active) = self.active_playback.take() else {
                    return;
                };
                if active.track_id != track_id {
                    self.active_playback = Some(active);
                    return;
                }
                if let Some(entry) = self.listen_tracker.finish(HistoryKind::Play, now_unix_ms()) {
                    self.record_completed_history(entry).await;
                }
                self.send_connect(
                    None,
                    SessionCommand::TrackEnded {
                        index: active.queue_index,
                    },
                )
                .await;
            }
            AudioEvent::Error { message, .. } => {
                self.record_audio_error(CoreError::Audio(message));
            }
        }
        self.sync_media_controls();
    }

    async fn on_media_command(&mut self, command: MediaCommand) {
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

    fn stop_local_playback(&mut self, kind: HistoryKind) {
        // Stop output before releasing the device so Connect never sees stale progress.
        let _ = self.audio.stop();
        self.active_playback = None;
        self.prefetched_track = None;
        if let Some(entry) = self.listen_tracker.finish(kind, now_unix_ms())
            && let Some(profile) = &self.active_profile
        {
            let _ = self.store.enqueue_history(&profile.id, &entry);
            let pending = self
                .store
                .pending_history_count(Some(&profile.id))
                .unwrap_or(0);
            self.shared.update_snapshot(|snapshot| {
                snapshot.pending_history_count = pending;
            });
        }
    }

    fn record_audio_error(&mut self, err: CoreError) {
        let _ = self.audio.stop();
        self.active_playback = None;
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.buffering = false;
            snapshot.playback.last_error = Some(err.to_string());
        });
        self.emit_error(None, err);
    }

    async fn record_completed_history(&mut self, entry: claveso_sdk::protocol::NewHistoryEntry) {
        let Some(profile_id) = self.active_profile.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        if let Err(err) = self.store.enqueue_history(&profile_id, &entry) {
            warn!(%err, "failed to persist history entry");
            return;
        }
        self.refresh_pending_history_count(&profile_id);
        self.flush_history(false).await;
    }

    async fn flush_history(&mut self, force: bool) {
        let (Some(profile), Some(gateway)) = (&self.active_profile, &self.active_gateway) else {
            return;
        };
        let profile_id = profile.id.clone();
        let now = now_unix_ms();
        let batch =
            match self
                .store
                .due_history_batch(&profile_id, now, MAX_HISTORY_BATCH.min(100), force)
            {
                Ok(rows) if !rows.is_empty() => rows,
                _ => return,
            };

        let entries: Vec<_> = batch.iter().map(|row| row.entry.clone()).collect();
        match gateway.record_history(&entries).await {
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
        self.refresh_pending_history_count(&profile_id);
    }

    fn refresh_pending_history_count(&self, profile_id: &ProfileId) {
        let count = self
            .store
            .pending_history_count(Some(profile_id))
            .unwrap_or(0);
        self.shared.update_snapshot(|snapshot| {
            snapshot.pending_history_count = count;
        });
    }

    async fn resolve_priority_tracks(
        &self,
        session: &claveso_sdk::protocol::SessionState,
        current_track_id: Option<Id>,
    ) {
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let existing = self.shared.snapshot_arc().queue_tracks.clone();
        let mut priority = Vec::new();
        if let Some(id) = current_track_id
            && !existing.contains_key(&id)
        {
            priority.push(id);
        }
        if let Some((_, next_id)) = next_prefetch_track(session)
            && !existing.contains_key(&next_id)
            && !priority.contains(&next_id)
        {
            priority.push(next_id);
        }
        if priority.is_empty() {
            return;
        }

        let mut fetched = Vec::new();
        for track_id in priority {
            if let Some(cached) = self.load_cached::<Track>("track", &track_id.to_string()) {
                fetched.push(cached);
                continue;
            }
            if let Ok(track) = gateway.track(track_id).await {
                fetched.push(track);
            }
        }
        self.cache_tracks(&fetched);
    }

    fn spawn_remaining_queue_fetch(&mut self, queue: &[Id]) {
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let existing = self.shared.snapshot_arc().queue_tracks.clone();
        let mut cached_hits = Vec::new();
        let mut missing = Vec::new();
        for &track_id in queue {
            if existing.contains_key(&track_id) || missing.contains(&track_id) {
                continue;
            }
            if let Some(cached) = self.load_cached::<Track>("track", &track_id.to_string()) {
                cached_hits.push(cached);
            } else {
                missing.push(track_id);
            }
        }
        if !cached_hits.is_empty() {
            self.cache_tracks(&cached_hits);
        }
        if missing.is_empty() {
            return;
        }
        let tx = self.tracks_tx.clone();
        self.queue_fetch_task = Some(tokio::spawn(async move {
            let mut batch = Vec::new();
            for track_id in missing {
                if let Ok(track) = gateway.track(track_id).await {
                    batch.push(track);
                    if batch.len() >= 16 && tx.send(std::mem::take(&mut batch)).await.is_err() {
                        return;
                    }
                }
            }
            if !batch.is_empty() {
                let _ = tx.send(batch).await;
            }
        }));
    }

    async fn sync_now_playing(&mut self, track_id: Id) {
        let snapshot = self.shared.snapshot_arc();
        let already_loaded = snapshot
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        let track = snapshot.queue_tracks.get(&track_id).cloned();
        if already_loaded && track.is_some() {
            return;
        }
        let lyrics = if let Some(gateway) = &self.active_gateway {
            if track.as_ref().is_some_and(|t| t.has_lyrics) {
                gateway.lyrics(track_id).await.ok().flatten()
            } else {
                None
            }
        } else {
            None
        };
        self.shared.update_snapshot(|snap| {
            snap.now_playing.track = track;
            snap.now_playing.lyrics = lyrics;
        });
    }

    fn sync_media_controls(&self) {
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
                        .get_cover(&profile.id, album.id, Some(256), now_unix_ms())
                        .ok()
                        .flatten()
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

        let position_ms = snapshot.current_position_ms().unwrap_or(0);
        let playback_state = match snapshot.connect.session.playback {
            Playback::Stopped => MediaPlaybackState::Stopped,
            Playback::Playing { .. } => MediaPlaybackState::Playing { position_ms },
            Playback::Paused { .. } | Playback::Buffering { .. } => {
                MediaPlaybackState::Paused { position_ms }
            }
        };
        let _ = self.media_controls.set_playback(playback_state);
    }

    async fn resolve_cover(
        &self,
        gateway: &Arc<dyn ServerGateway>,
        album_id: Id,
        size: Option<u32>,
    ) -> Result<PathBuf, CoreError> {
        let Some(profile) = &self.active_profile else {
            return Err(CoreError::AuthRequired);
        };
        let now = now_unix_ms();
        if let Some(path) = self.store.get_cover(&profile.id, album_id, size, now)? {
            return Ok(path);
        }
        let payload = gateway.album_cover(album_id, size).await?;
        self.store.put_cover(
            &profile.id,
            album_id,
            size,
            &payload.content_type,
            &payload.bytes,
            now,
        )
    }

    fn cache_tracks(&self, tracks: &[Track]) {
        if tracks.is_empty() {
            return;
        }
        for track in tracks {
            self.store_cached("track", &track.id.to_string(), track);
        }
        self.shared.update_snapshot(|snapshot| {
            let mut next: HashMap<Id, Track> = (*snapshot.queue_tracks).clone();
            for track in tracks {
                next.insert(track.id, track.clone());
            }
            snapshot.queue_tracks = Arc::new(next);
        });
    }

    fn store_cached<T: serde::Serialize>(&self, kind: &str, item_id: &str, value: &T) {
        if let Some(profile) = &self.active_profile {
            let _ = self
                .store
                .put_metadata(&profile.id, kind, item_id, value, now_unix_ms());
        }
    }

    fn load_cached<T: serde::de::DeserializeOwned>(&self, kind: &str, item_id: &str) -> Option<T> {
        let profile = self.active_profile.as_ref()?;
        self.store
            .get_metadata(&profile.id, kind, item_id)
            .ok()
            .flatten()
    }

    async fn send_connect(&self, request_id: Option<RequestId>, command: SessionCommand) {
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

    fn emit_error(&self, request_id: Option<RequestId>, error: CoreError) {
        self.shared.emit(&Event::Error { request_id, error });
    }
}

enum PlaylistEdit {
    Rename(String),
    Add(Vec<Id>),
    Remove(usize),
    Move { from: usize, to: usize },
}

const fn toggle_command(playback: Playback) -> SessionCommand {
    match playback {
        Playback::Playing { .. } | Playback::Buffering { .. } => SessionCommand::Pause,
        Playback::Paused { .. } | Playback::Stopped => SessionCommand::Resume,
    }
}

const fn map_connect_status(status: SdkConnectStatus) -> ConnectStatus {
    match status {
        SdkConnectStatus::Connected => ConnectStatus::Connected,
        SdkConnectStatus::Reconnecting => ConnectStatus::Reconnecting,
        SdkConnectStatus::Closed => ConnectStatus::Closed,
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}
