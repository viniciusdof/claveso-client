use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use claveso_sdk::protocol::{
    HistoryKind, HistoryReceipt, Id, Lyrics, Playback, PlaylistDetail, Repeat, ServerInfo,
    SessionCommand, SessionState, Track, limits::MAX_HISTORY_BATCH,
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
use crate::storage::{LocalStore, PendingHistoryRow};
use crate::{AppSnapshot, Command, CoreError, Event, RequestId};

const HISTORY_FLUSH_INTERVAL: Duration = Duration::from_secs(30);
const INTERNAL_CHANNEL_CAPACITY: usize = 64;

type Apply = Box<dyn FnOnce(&mut CoreActor) + Send>;

enum Reply {
    Apply(Apply),
    Play {
        request_id: RequestId,
        result: Result<(Vec<Track>, usize), CoreError>,
    },
}

struct QueryDone {
    epoch: u64,
    reply: Reply,
}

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
    gateway_epoch: u64,
    query_tx: mpsc::UnboundedSender<QueryDone>,
    playlist_tx: Option<mpsc::UnboundedSender<(RequestId, Command)>>,
    latest_play: Option<RequestId>,
    history_flushing: bool,
    history_force_pending: bool,
    last_reported_ms: u64,
    listen_tracker: ListenTracker,
}

struct Inbox {
    cmd: mpsc::Receiver<Envelope>,
    shutdown: watch::Receiver<bool>,
    connect: mpsc::Receiver<ConnectState>,
    audio: mpsc::UnboundedReceiver<AudioEvent>,
    position: watch::Receiver<Option<(Id, u64)>>,
    media: mpsc::UnboundedReceiver<MediaCommand>,
    tracks: mpsc::Receiver<Vec<Track>>,
    queries: mpsc::UnboundedReceiver<QueryDone>,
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
        let (audio_tx, audio_rx) = mpsc::unbounded_channel();
        let (position_tx, position_rx) = watch::channel(None);
        adapters
            .audio
            .set_event_sink(Arc::new(move |event| match event {
                AudioEvent::Position {
                    track_id,
                    position_ms,
                } => {
                    position_tx.send_replace(Some((track_id, position_ms)));
                }
                other => {
                    let _ = audio_tx.send(other);
                }
            }));

        let (media_tx, media_rx) = mpsc::unbounded_channel();
        adapters
            .media_controls
            .set_command_sink(Arc::new(move |cmd| {
                let _ = media_tx.send(cmd);
            }));

        let (connect_tx, connect_rx) = mpsc::channel(INTERNAL_CHANNEL_CAPACITY);
        let (tracks_tx, tracks_rx) = mpsc::channel(INTERNAL_CHANNEL_CAPACITY);
        let (query_tx, query_rx) = mpsc::unbounded_channel();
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
            gateway_epoch: 0,
            query_tx,
            playlist_tx: None,
            latest_play: None,
            history_flushing: false,
            history_force_pending: false,
            last_reported_ms: 0,
            listen_tracker: ListenTracker::default(),
        };

        runtime.spawn(actor.run(Inbox {
            cmd: cmd_rx,
            shutdown: shutdown_rx,
            connect: connect_rx,
            audio: audio_rx,
            position: position_rx,
            media: media_rx,
            tracks: tracks_rx,
            queries: query_rx,
        }));
    }

    async fn run(mut self, mut inbox: Inbox) {
        self.restore_initial_profiles().await;
        let mut history_tick = tokio::time::interval(HISTORY_FLUSH_INTERVAL);
        history_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        history_tick.tick().await;

        loop {
            tokio::select! {
                biased;
                changed = inbox.shutdown.changed() => {
                    if changed.is_err() || *inbox.shutdown.borrow() {
                        break;
                    }
                }
                envelope = inbox.cmd.recv() => {
                    let Some(Envelope { request_id, command }) = envelope else {
                        break;
                    };
                    debug!(?request_id, ?command, "dispatching command");
                    self.handle_command(request_id, command).await;
                }
                Some(connect_state) = inbox.connect.recv() => {
                    self.on_connect_state(connect_state).await;
                }
                Some(audio_event) = inbox.audio.recv() => {
                    self.on_audio_event(audio_event).await;
                }
                Some(media_cmd) = inbox.media.recv() => {
                    self.on_media_command(media_cmd).await;
                }
                Some(done) = inbox.queries.recv() => {
                    self.on_query_done(done).await;
                }
                Ok(()) = inbox.position.changed() => {
                    let latest = *inbox.position.borrow_and_update();
                    if let Some((track_id, position_ms)) = latest {
                        self.on_audio_event(AudioEvent::Position { track_id, position_ms }).await;
                    }
                }
                Some(tracks) = inbox.tracks.recv() => {
                    self.cache_tracks(&tracks);
                }
                _ = history_tick.tick() => {
                    self.flush_history(false);
                }
            }
        }
        self.teardown();
    }

    async fn on_query_done(&mut self, done: QueryDone) {
        if done.epoch != self.gateway_epoch {
            debug!("dropping reply from a previous sign-in");
            return;
        }
        match done.reply {
            Reply::Apply(apply) => apply(self),
            Reply::Play { request_id, .. } if self.latest_play != Some(request_id) => {
                debug!(?request_id, "dropping play superseded by a newer one");
            }
            Reply::Play { request_id, result } => match result {
                Ok((tracks, start_index)) => {
                    self.cache_tracks(&tracks);
                    let tracks = tracks.iter().map(|t| t.id).collect();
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
        }
    }

    fn spawn_reply(&self, reply: impl Future<Output = Reply> + Send + 'static) {
        let tx = self.query_tx.clone();
        let epoch = self.gateway_epoch;
        tokio::spawn(async move {
            let reply = reply.await;
            let _ = tx.send(QueryDone { epoch, reply });
        });
    }

    fn spawn_query<T: Send + 'static>(
        &self,
        request_id: RequestId,
        query: impl Future<Output = Result<T, CoreError>> + Send + 'static,
        on_ok: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        self.spawn_reply(async move { Reply::Apply(reply(request_id, query.await, on_ok)) });
    }

    fn set_gateway(
        &mut self,
        gateway: Option<Arc<dyn ServerGateway>>,
    ) -> Option<Arc<dyn ServerGateway>> {
        self.gateway_epoch += 1;
        self.history_flushing = false;
        self.history_force_pending = false;
        self.playlist_tx = gateway.as_ref().map(|gateway| {
            let (tx, rx) = mpsc::unbounded_channel();
            let lane = PlaylistLane {
                gateway: Arc::clone(gateway),
                revisions: HashMap::new(),
            };
            tokio::spawn(lane.run(rx, self.query_tx.clone(), self.gateway_epoch));
            tx
        });
        std::mem::replace(&mut self.active_gateway, gateway)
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
            Command::FlushHistory => self.flush_history(true),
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
        self.set_gateway(Some(authed_gateway));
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
        self.flush_history(false);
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
        self.set_gateway(Some(gateway));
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
        self.flush_history(false);
    }

    async fn handle_sign_out(&mut self, request_id: RequestId) {
        self.disconnect_session();
        if let Some(gateway) = self.set_gateway(None)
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
        let snapshot = self.shared.snapshot_arc();
        let playing = self.active_playback.as_ref().map(|active| active.track_id);
        for track_id in playing.into_iter().chain(self.prefetched_track) {
            let _ = self
                .audio
                .set_gain_linear(track_id, track_gain(&snapshot, track_id));
        }
    }

    async fn handle_authed_command(&mut self, request_id: RequestId, command: Command) {
        let Some(gateway) = self.active_gateway.clone() else {
            self.emit_error(Some(request_id), CoreError::AuthRequired);
            return;
        };

        if matches!(
            command,
            Command::PlayAlbum { .. } | Command::PlayPlaylist { .. } | Command::PlayQueue { .. }
        ) {
            self.latest_play = Some(request_id);
        }
        if let Some(session_cmd) = self.to_session_command(&command) {
            self.send_connect(Some(request_id), session_cmd).await;
            return;
        }

        match command {
            Command::PlayAlbum {
                album_id,
                start_index,
            } => self.spawn_reply(async move {
                let result = gateway
                    .album(album_id)
                    .await
                    .map(|detail| (detail.tracks, start_index));
                Reply::Play { request_id, result }
            }),
            Command::PlayPlaylist {
                playlist_id,
                start_index,
            } => self.spawn_reply(async move {
                let result = gateway
                    .playlist(playlist_id)
                    .await
                    .and_then(|detail| playable_queue(&detail, start_index));
                Reply::Play { request_id, result }
            }),
            Command::LoadPlaylists { .. }
            | Command::LoadPlaylist { .. }
            | Command::CreatePlaylist { .. }
            | Command::RenamePlaylist { .. }
            | Command::DeletePlaylist { .. }
            | Command::AddToPlaylist { .. }
            | Command::RemoveFromPlaylist { .. }
            | Command::MoveInPlaylist { .. } => {
                if let Some(lane) = &self.playlist_tx {
                    let _ = lane.send((request_id, command));
                }
            }
            other => self.handle_catalog_command(request_id, gateway, other),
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

    fn handle_catalog_command(
        &mut self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        command: Command,
    ) {
        match command {
            Command::LoadArtists { query } => self.spawn_query(
                request_id,
                async move { gateway.artists(&query).await },
                move |actor, page| {
                    actor
                        .shared
                        .emit(&Event::ArtistsLoaded { request_id, page });
                },
            ),
            Command::LoadArtist { id } => self.spawn_query(
                request_id,
                async move { gateway.artist(id).await },
                move |actor, detail| {
                    actor.store_cached("artist", &id.to_string(), &detail);
                    actor.shared.emit(&Event::ArtistLoaded {
                        request_id,
                        detail: Box::new(detail),
                    });
                },
            ),
            Command::LoadAlbums { query } => self.spawn_query(
                request_id,
                async move { gateway.albums(&query).await },
                move |actor, page| actor.shared.emit(&Event::AlbumsLoaded { request_id, page }),
            ),
            Command::LoadAlbum { id } => self.spawn_query(
                request_id,
                async move { gateway.album(id).await },
                move |actor, detail| {
                    actor.cache_tracks(&detail.tracks);
                    actor.store_cached("album", &id.to_string(), &detail);
                    actor.shared.emit(&Event::AlbumLoaded {
                        request_id,
                        detail: Box::new(detail),
                    });
                },
            ),
            Command::LoadTrack { id } => self.spawn_query(
                request_id,
                async move { gateway.track(id).await },
                move |actor, track| {
                    actor.cache_tracks(std::slice::from_ref(&track));
                    actor.shared.emit(&Event::TrackLoaded {
                        request_id,
                        track: Box::new(track),
                    });
                },
            ),
            Command::Search { query } => self.spawn_query(
                request_id,
                async move {
                    let results = gateway.search(&query).await?;
                    Ok((query.q, results))
                },
                move |actor, (query, results)| {
                    actor.cache_tracks(&results.tracks);
                    actor.shared.emit(&Event::SearchCompleted {
                        request_id,
                        query,
                        results: Box::new(results),
                    });
                },
            ),
            Command::LoadCover { album_id, size } => {
                self.handle_load_cover(request_id, gateway, album_id, size);
            }
            Command::LoadLyrics { track_id } => self.spawn_query(
                request_id,
                async move { gateway.lyrics(track_id).await },
                move |actor, lyrics| {
                    actor.set_lyrics_if_current(track_id, lyrics.as_ref());
                    actor.shared.emit(&Event::LyricsLoaded {
                        request_id,
                        track_id,
                        lyrics,
                    });
                },
            ),
            Command::LoadHistory { query } => self.spawn_query(
                request_id,
                async move { gateway.history(&query).await },
                move |actor, page| {
                    actor
                        .shared
                        .emit(&Event::HistoryLoaded { request_id, page });
                },
            ),
            _ => {}
        }
    }

    fn handle_load_cover(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        album_id: Id,
        size: Option<u32>,
    ) {
        let Some(profile) = &self.active_profile else {
            self.emit_error(Some(request_id), CoreError::AuthRequired);
            return;
        };
        match self
            .store
            .get_cover(&profile.id, album_id, size, now_unix_ms())
        {
            Ok(Some(path)) => self.shared.emit(&Event::CoverReady {
                request_id,
                album_id,
                size,
                path,
            }),
            Err(err) => self.emit_error(Some(request_id), err),
            Ok(None) => self.spawn_query(
                request_id,
                async move { gateway.album_cover(album_id, size).await },
                move |actor, payload| {
                    let stored = actor
                        .active_profile
                        .as_ref()
                        .ok_or(CoreError::AuthRequired)
                        .and_then(|profile| {
                            actor.store.put_cover(
                                &profile.id,
                                album_id,
                                size,
                                &payload.content_type,
                                &payload.bytes,
                                now_unix_ms(),
                            )
                        });
                    match stored {
                        Ok(path) => actor.shared.emit(&Event::CoverReady {
                            request_id,
                            album_id,
                            size,
                            path,
                        }),
                        Err(err) => actor.emit_error(Some(request_id), err),
                    }
                },
            ),
        }
    }

    fn set_lyrics_if_current(&self, track_id: Id, lyrics: Option<&Lyrics>) {
        let is_current = self
            .shared
            .snapshot_arc()
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        if is_current {
            self.shared.update_snapshot(|snapshot| {
                snapshot.now_playing.lyrics = lyrics.cloned();
            });
        }
    }

    fn emit_playlist_loaded(&mut self, request_id: RequestId, detail: PlaylistDetail) {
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
            self.sync_now_playing(track_id);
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
                    } else if let Err(err) = self.audio.seek(active.track_id, position_ms) {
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
        let _ = self.audio.set_volume(state.session.volume);
        let adopted = !is_seek_reload && self.audio.adopt(track_id);
        if adopted {
            let _ = self
                .audio
                .set_gain_linear(track_id, track_gain(&snapshot, track_id));
        } else {
            let plan = self
                .server_info
                .as_ref()
                .map_or(StreamPlan::Original { offset_bytes: 0 }, |info| {
                    resolve_stream_plan(&snapshot.playback.audio_quality, info, position_ms)
                });
            let stream_result = match plan {
                StreamPlan::Original { offset_bytes } => {
                    gateway.stream(track_id, offset_bytes).await
                }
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
            source.gain_linear = track_gain(&snapshot, track_id);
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
                let _ = self.audio.seek(track_id, position_ms);
            }
        }
        if paused {
            let _ = self.audio.pause();
        }

        let now = now_unix_ms();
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
            source.gain_linear = track_gain(&snapshot, next_track_id);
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

    fn record_completed_history(&mut self, entry: &claveso_sdk::protocol::NewHistoryEntry) {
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

    fn flush_history(&mut self, force: bool) {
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

    fn sync_now_playing(&self, track_id: Id) {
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
        let has_lyrics = track.as_ref().is_some_and(|t| t.has_lyrics);
        self.shared.update_snapshot(|snap| {
            snap.now_playing.track = track;
            snap.now_playing.lyrics = None;
        });
        if let Some(gateway) = self.active_gateway.clone().filter(|_| has_lyrics) {
            self.spawn_reply(async move {
                let lyrics = gateway.lyrics(track_id).await;
                Reply::Apply(Box::new(move |actor: &mut Self| {
                    if let Ok(lyrics) = lyrics {
                        actor.set_lyrics_if_current(track_id, lyrics.as_ref());
                    }
                }))
            });
        }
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

fn reply<T: Send + 'static>(
    request_id: RequestId,
    result: Result<T, CoreError>,
    on_ok: impl FnOnce(&mut CoreActor, T) + Send + 'static,
) -> Apply {
    Box::new(move |actor| match result {
        Ok(value) => on_ok(actor, value),
        Err(err) => actor.emit_error(Some(request_id), err),
    })
}

fn playable_queue(
    detail: &PlaylistDetail,
    start_index: usize,
) -> Result<(Vec<Track>, usize), CoreError> {
    let playable = detail
        .entries
        .get(start_index)
        .is_some_and(|entry| entry.track.is_some());
    if !playable {
        return Err(CoreError::NotFound(
            "playlist entry is unavailable".to_owned(),
        ));
    }
    let start = detail.entries[..start_index]
        .iter()
        .filter(|entry| entry.track.is_some())
        .count();
    let tracks = detail
        .entries
        .iter()
        .filter_map(|entry| entry.track.clone())
        .collect();
    Ok((tracks, start))
}

struct PlaylistLane {
    gateway: Arc<dyn ServerGateway>,
    revisions: HashMap<Id, i64>,
}

impl PlaylistLane {
    async fn run(
        mut self,
        mut rx: mpsc::UnboundedReceiver<(RequestId, Command)>,
        tx: mpsc::UnboundedSender<QueryDone>,
        epoch: u64,
    ) {
        while let Some((request_id, command)) = rx.recv().await {
            let apply = self.handle(request_id, command).await;
            if tx
                .send(QueryDone {
                    epoch,
                    reply: Reply::Apply(apply),
                })
                .is_err()
            {
                return;
            }
        }
    }

    async fn handle(&mut self, request_id: RequestId, command: Command) -> Apply {
        let edited_id = match &command {
            Command::RenamePlaylist { id, .. }
            | Command::AddToPlaylist { id, .. }
            | Command::RemoveFromPlaylist { id, .. }
            | Command::MoveInPlaylist { id, .. } => Some(*id),
            _ => None,
        };
        let result = match command {
            Command::LoadPlaylists { query } => {
                return reply(
                    request_id,
                    self.gateway.playlists(&query).await,
                    move |actor, page| {
                        actor
                            .shared
                            .emit(&Event::PlaylistsLoaded { request_id, page });
                    },
                );
            }
            Command::LoadPlaylist { id } => {
                let result = self.gateway.playlist(id).await;
                if let Ok(detail) = &result {
                    self.remember(detail);
                }
                return reply(request_id, result, move |actor, detail| {
                    actor.emit_playlist_loaded(request_id, detail);
                });
            }
            Command::DeletePlaylist { id } => {
                let result = self.gateway.delete_playlist(id).await;
                if result.is_ok() {
                    self.revisions.remove(&id);
                }
                return reply(request_id, result, move |actor, ()| {
                    actor
                        .shared
                        .emit(&Event::PlaylistDeleted { request_id, id });
                });
            }
            Command::CreatePlaylist { name, tracks } => {
                self.gateway.create_playlist(&name, &tracks).await
            }
            Command::RenamePlaylist { id, name } => self.edit(id, PlaylistEdit::Rename(name)).await,
            Command::AddToPlaylist { id, tracks } => self.edit(id, PlaylistEdit::Add(tracks)).await,
            Command::RemoveFromPlaylist { id, position } => {
                self.edit(id, PlaylistEdit::Remove(position)).await
            }
            Command::MoveInPlaylist { id, from, to } => {
                self.edit(id, PlaylistEdit::Move { from, to }).await
            }
            _ => return Box::new(|_| {}),
        };
        match result {
            Ok(detail) => {
                self.remember(&detail);
                Box::new(move |actor| {
                    actor.shared.emit(&Event::PlaylistUpdated {
                        request_id,
                        detail: Box::new(detail),
                    });
                })
            }
            Err(CoreError::Conflict) => {
                let reloaded = match edited_id {
                    Some(id) => self.gateway.playlist(id).await.ok(),
                    None => None,
                };
                if let Some(detail) = &reloaded {
                    self.remember(detail);
                }
                Box::new(move |actor| {
                    if let Some(detail) = reloaded {
                        actor.emit_playlist_loaded(request_id, detail);
                    }
                    actor.emit_error(Some(request_id), CoreError::Conflict);
                })
            }
            Err(err) => Box::new(move |actor| actor.emit_error(Some(request_id), err)),
        }
    }

    fn remember(&mut self, detail: &PlaylistDetail) {
        self.revisions
            .insert(detail.playlist.id, detail.playlist.revision);
    }

    async fn edit(&self, id: Id, edit: PlaylistEdit) -> Result<PlaylistDetail, CoreError> {
        let gateway = &self.gateway;
        let revision = match (self.revisions.get(&id), &edit) {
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
}

enum PlaylistEdit {
    Rename(String),
    Add(Vec<Id>),
    Remove(usize),
    Move { from: usize, to: usize },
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
