mod auth;
mod history;
mod jam;
mod library;
mod local;
mod playback;
mod playlist;
mod session;

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use claveso_sdk::ConnectState;
use claveso_sdk::protocol::{HistoryKind, Id, ServerInfo, Track};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::debug;

use self::library::TrackFetch;
use self::playlist::PlaylistLane;
use crate::clock::Clock;
use crate::config::{AudioQuality, CoreConfig, ServerProfile};
use crate::handle::{Envelope, InFlight, SharedState};
use crate::history::ListenTracker;
use crate::playback::{ActivePlayback, quality_offered};
use crate::ports::{
    AudioBackend, AudioEvent, GatewayConnect, GatewayFactory, MediaCommand, MediaControls,
    MediaPlaybackState, PlatformAdapters, SecretStore, ServerGateway,
};
use crate::settings::SettingsStore;
use crate::storage::LocalStore;
use crate::{AuthState, Command, CoreError, Event, RequestId};

const HISTORY_FLUSH_INTERVAL: Duration = Duration::from_secs(30);
const INTERNAL_CHANNEL_CAPACITY: usize = 64;

type Apply = Box<dyn FnOnce(&mut CoreActor) + Send>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum StreamKind {
    #[default]
    Direct,
    Transcode,
}

impl StreamKind {
    const fn new(transcoded: bool) -> Self {
        if transcoded {
            Self::Transcode
        } else {
            Self::Direct
        }
    }

    const fn transcoded(self) -> bool {
        matches!(self, Self::Transcode)
    }
}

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
    in_flight: Option<InFlight>,
}

pub(crate) struct CoreActor {
    config: CoreConfig,
    clock: Clock,
    settings: SettingsStore,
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
    last_queue_fetch: Option<(u64, u64)>,
    tracks_tx: mpsc::Sender<TrackFetch>,
    server_info: Option<ServerInfo>,
    active_playback: Option<ActivePlayback>,
    active_stream: StreamKind,
    prefetched_track: Option<Id>,
    prefetched_stream: StreamKind,
    gateway_epoch: u64,
    query_tx: mpsc::UnboundedSender<QueryDone>,
    playlist_tx: Option<mpsc::UnboundedSender<(RequestId, Command)>>,
    latest_play: Option<RequestId>,
    related_generations: [Arc<AtomicU64>; 3],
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
    tracks: mpsc::Receiver<TrackFetch>,
    queries: mpsc::UnboundedReceiver<QueryDone>,
}

impl CoreActor {
    #[expect(
        clippy::too_many_arguments,
        reason = "actor wiring: runtime, state, adapters, and channels"
    )]
    pub(crate) fn spawn(
        runtime: &tokio::runtime::Runtime,
        config: CoreConfig,
        settings: SettingsStore,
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
            clock: adapters.clock,
            settings,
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
            active_stream: StreamKind::Direct,
            prefetched_track: None,
            prefetched_stream: StreamKind::Direct,
            gateway_epoch: 0,
            query_tx,
            playlist_tx: None,
            latest_play: None,
            related_generations: std::array::from_fn(|_| Arc::new(AtomicU64::new(0))),
            last_queue_fetch: None,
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
                Some(message) = inbox.tracks.recv() => {
                    self.on_track_fetch(message);
                }
                _ = history_tick.tick() => {
                    self.flush_history(false);
                }
            }
        }
        self.teardown();
    }

    async fn on_query_done(&mut self, done: QueryDone) {
        let QueryDone {
            epoch,
            reply,
            in_flight: _in_flight,
        } = done;
        if epoch != self.gateway_epoch {
            debug!("dropping reply from a previous sign-in");
            return;
        }
        match reply {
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
                        claveso_sdk::protocol::SessionCommand::PlayQueue {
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
        let in_flight = Some(self.shared.track_reply());
        tokio::spawn(async move {
            let reply = reply.await;
            let _ = tx.send(QueryDone {
                epoch,
                reply,
                in_flight,
            });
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
        for generation in &self.related_generations {
            generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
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

    fn quality_is_offered(&self, quality: &AudioQuality) -> bool {
        quality_offered(quality, self.server_info.as_ref())
    }

    fn auto_max_bitrate(&self) -> u32 {
        self.server_info.as_ref().map_or(
            crate::playback::AUTO_FALLBACK_MAX_BITRATE_KBPS,
            crate::playback::auto_max_bitrate,
        )
    }

    fn sync_quality_with_server(&mut self) {
        let Ok(quality) = self.settings.current().audio_quality() else {
            return;
        };
        if self.quality_is_offered(&quality) {
            return;
        }
        let error = match quality {
            AudioQuality::Transcode { profile } => CoreError::ProfileUnavailable { profile },
            AudioQuality::Auto => CoreError::AutoUnavailable,
            AudioQuality::Original => return,
        };
        self.reset_quality_to_original(error);
    }

    fn reset_quality_to_original(&mut self, error: CoreError) {
        if let Err(err) = self
            .settings
            .update(|settings| settings.set_quality(&AudioQuality::Original))
        {
            self.emit_error(None, err);
            return;
        }
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.audio_quality = AudioQuality::Original;
        });
        self.emit_error(None, error);
    }

    fn discard_related(&self) {
        for generation in &self.related_generations {
            generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    async fn refresh_server_info(&mut self) -> Result<(), CoreError> {
        let Some(gateway) = self.active_gateway.clone() else {
            return Err(CoreError::Disconnected("not signed in".to_owned()));
        };
        let info = gateway.info().await?;
        self.server_info = Some(info.clone());
        self.shared.update_snapshot(|snapshot| {
            if let AuthState::SignedIn { server_info, .. } = &mut snapshot.auth {
                **server_info = info;
            }
        });
        Ok(())
    }

    fn teardown(&mut self) {
        if let Some(task) = self.connect_task.take() {
            task.abort();
        }
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        self.active_connect = None;
        if let Some(entry) = self
            .listen_tracker
            .finish(HistoryKind::Skip, self.clock.now_ms())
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
            Command::SetAudioQuality { quality } => self.set_audio_quality(request_id, quality),
            Command::SetReplayGain { mode, preamp_db } => {
                self.handle_set_replay_gain(request_id, mode, preamp_db);
            }
            Command::AdjustPreamp { delta_db } => {
                self.handle_adjust_preamp(request_id, delta_db);
            }
            Command::SetTheme { variant } => {
                if let Err(err) = self.settings.update(|settings| settings.set_theme(variant)) {
                    self.emit_error(Some(request_id), err);
                    return;
                }
                self.shared.update_snapshot(|snapshot| {
                    snapshot.ui.theme = variant;
                });
            }
            Command::ToggleTheme => {
                let variant = self.settings.current().theme().toggled();
                if let Err(err) = self.settings.update(|settings| settings.set_theme(variant)) {
                    self.emit_error(Some(request_id), err);
                    return;
                }
                self.shared.update_snapshot(|snapshot| {
                    snapshot.ui.theme = variant;
                });
            }
            Command::SetLocale { locale } => {
                if let Err(err) = self.settings.update(|settings| settings.set_locale(locale)) {
                    self.emit_error(Some(request_id), err);
                    return;
                }
                self.shared.update_snapshot(|snapshot| {
                    snapshot.ui.locale_choice = locale;
                });
            }
            Command::SetWaveform { enabled } => self.set_waveform(request_id, enabled),
            Command::FlushHistory => self.flush_history(true),
            Command::RefreshOutputDevices => self.refresh_output_devices(request_id),
            Command::SetOutputDevice { device } => self.set_output_device(request_id, device),
            Command::RefreshCacheUsage => self.refresh_cache_usage(request_id),
            Command::SetCacheLimit { max_size_mb } => {
                self.set_cache_limit(request_id, max_size_mb);
            }
            Command::ClearCache => self.clear_cache(request_id),
            Command::DiscardRelated => self.discard_related(),
            other => {
                self.handle_authed_command(request_id, other).await;
            }
        }
    }

    fn set_audio_quality(&mut self, request_id: RequestId, quality: AudioQuality) {
        if !self.quality_is_offered(&quality) {
            let error = match quality {
                AudioQuality::Auto => CoreError::AutoUnavailable,
                _ => CoreError::InvalidConfig(
                    "transcode profile is not offered by the server".to_owned(),
                ),
            };
            self.emit_error(Some(request_id), error);
            return;
        }
        if let Err(err) = self
            .settings
            .update(|settings| settings.set_quality(&quality))
        {
            self.emit_error(Some(request_id), err);
            return;
        }
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.audio_quality = quality;
        });
    }

    fn set_waveform(&mut self, request_id: RequestId, enabled: bool) {
        if let Err(err) = self
            .settings
            .update(|settings| settings.set_waveform(enabled))
        {
            self.emit_error(Some(request_id), err);
            return;
        }
        let track_id = self
            .shared
            .snapshot_arc()
            .now_playing
            .track
            .as_ref()
            .map(|track| track.id);
        self.shared.update_snapshot(|snapshot| {
            snapshot.ui.waveform = enabled;
            if !enabled {
                snapshot.now_playing.waveform = None;
            }
        });
        if enabled && let Some(track_id) = track_id {
            self.request_waveform(track_id);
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
