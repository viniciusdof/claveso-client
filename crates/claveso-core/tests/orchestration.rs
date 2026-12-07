//! Offline orchestration tests for `claveso-core`.

use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use claveso_core::protocol::{
    Album, AlbumDetail, AlbumRef, Artist, ArtistDetail, ArtistListQuery, ArtistRef, CurrentUser,
    HistoryEntry, HistoryReceipt, Id, Invitations, ListQuery, Lyrics, LyricsText, NewHistoryEntry,
    Page, PageQuery, Playback, Playlist, PlaylistDetail, Repeat, ReplayGain, SearchQuery,
    SearchResults, ServerFeatures, ServerInfo, SessionCommand, SessionState, SignInResponse,
    SyncedLine, Track, TranscodeProfile,
};
use claveso_core::{
    AudioBackend, AudioEvent, AudioEventSink, AudioQuality, AudioSource, AudioStreamReader,
    AuthState, ClientFlavor, Command, ConnectStatus, Core, CoreConfig, CoreError, CoverPayload,
    Event, GatewayConnect, GatewayFactory, InMemorySecretStore, MediaCommand, MediaCommandSink,
    MediaControls, MediaMetadata, MediaPlaybackState, PlatformAdapters, ProfileId, SecretKey,
    SecretStore, SecretString, ServerGateway,
};
use claveso_sdk::{ConnectState, ConnectStatus as SdkConnectStatus};
use tokio::sync::watch;
use uuid::Uuid;

struct EmptyReader;

impl AudioStreamReader for EmptyReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        Ok(None)
    }
}

#[derive(Default)]
struct FakeAudioBackend {
    sink: Mutex<Option<AudioEventSink>>,
    loaded: Mutex<Vec<Id>>,
    prefetched: Mutex<Vec<Id>>,
    last_gain: Mutex<Option<f32>>,
    stop_count: AtomicUsize,
}

impl FakeAudioBackend {
    fn emit(&self, event: AudioEvent) {
        if let Ok(guard) = self.sink.lock()
            && let Some(sink) = guard.as_ref()
        {
            sink(event);
        }
    }

    fn loaded_tracks(&self) -> Vec<Id> {
        self.loaded
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    fn prefetched_tracks(&self) -> Vec<Id> {
        self.prefetched
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    fn last_gain(&self) -> Option<f32> {
        self.last_gain.lock().ok().and_then(|g| *g)
    }
}

impl AudioBackend for FakeAudioBackend {
    fn set_event_sink(&self, sink: AudioEventSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.loaded.lock() {
            guard.push(source.track_id);
        }
        Ok(())
    }

    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.prefetched.lock() {
            guard.push(source.track_id);
        }
        Ok(())
    }

    fn pause(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn resume(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn seek(&self, _position_ms: u64) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_volume(&self, _volume: u8) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_gain_linear(&self, gain: f32) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.last_gain.lock() {
            *guard = Some(gain);
        }
        Ok(())
    }

    fn stop(&self) -> Result<(), CoreError> {
        self.stop_count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Default)]
struct FakeMediaControls {
    sink: Mutex<Option<MediaCommandSink>>,
}

impl FakeMediaControls {
    fn emit(&self, command: MediaCommand) {
        if let Ok(guard) = self.sink.lock()
            && let Some(sink) = guard.as_ref()
        {
            sink(command);
        }
    }
}

impl MediaControls for FakeMediaControls {
    fn set_command_sink(&self, sink: MediaCommandSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn set_metadata(&self, _metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_playback(&self, _state: MediaPlaybackState) -> Result<(), CoreError> {
        Ok(())
    }
}

struct FakeConnect {
    tx: watch::Sender<ConnectState>,
    rx: watch::Receiver<ConnectState>,
    commands: Arc<Mutex<Vec<SessionCommand>>>,
}

impl FakeConnect {
    fn new(device_id: Id, commands: Arc<Mutex<Vec<SessionCommand>>>) -> Self {
        let initial = ConnectState {
            status: SdkConnectStatus::Connected,
            device_id,
            session: SessionState {
                id: Id::from(1),
                seq: 1,
                queue: Vec::new(),
                playback: Playback::Stopped,
                active_device: Some(device_id),
                volume: 80,
                shuffle: None,
                repeat: Repeat::Off,
                members: Vec::new(),
            },
            devices: Vec::new(),
            invitations: Invitations::default(),
            clock_offset_ms: 0,
        };
        let (tx, rx) = watch::channel(initial);
        Self { tx, rx, commands }
    }
}

#[async_trait]
impl GatewayConnect for FakeConnect {
    fn state(&self) -> ConnectState {
        self.rx.borrow().clone()
    }

    fn subscribe(&self) -> watch::Receiver<ConnectState> {
        self.rx.clone()
    }

    async fn send(&self, command: SessionCommand) -> Result<(), CoreError> {
        if matches!(command, SessionCommand::PlayQueue { .. })
            && self.tx.borrow().session.active_device.is_none()
        {
            return Err(CoreError::Validation("no_active_device".to_owned()));
        }
        if let Ok(mut guard) = self.commands.lock() {
            guard.push(command.clone());
        }
        self.tx.send_modify(|state| {
            state.session.seq += 1;
            match command {
                SessionCommand::PlayQueue {
                    tracks,
                    start_index,
                } => {
                    state.session.queue = tracks;
                    state.session.playback = Playback::Playing {
                        index: start_index,
                        position_ms: 0,
                        anchored_at_ms: state.server_now_ms(),
                    };
                }
                SessionCommand::TransferTo { device_id } => {
                    state.session.active_device = Some(device_id);
                }
                SessionCommand::TrackEnded { index } => {
                    if index + 1 < state.session.queue.len() {
                        state.session.playback = Playback::Playing {
                            index: index + 1,
                            position_ms: 0,
                            anchored_at_ms: state.server_now_ms(),
                        };
                    } else {
                        state.session.playback = Playback::Stopped;
                    }
                }
                SessionCommand::Pause => {
                    if let Some(index) = state.session.playback.index() {
                        state.session.playback = Playback::Paused {
                            index,
                            position_ms: state.position_ms().unwrap_or(0),
                        };
                    }
                }
                SessionCommand::Resume => {
                    if let Some(index) = state.session.playback.index() {
                        state.session.playback = Playback::Playing {
                            index,
                            position_ms: state.position_ms().unwrap_or(0),
                            anchored_at_ms: state.server_now_ms(),
                        };
                    }
                }
                SessionCommand::Seek { position_ms } => {
                    if let Some(index) = state.session.playback.index() {
                        state.session.playback = Playback::Playing {
                            index,
                            position_ms,
                            anchored_at_ms: state.server_now_ms(),
                        };
                    }
                }
                _ => {}
            }
        });
        Ok(())
    }
}

struct FakeServer {
    device_id: Id,
    tracks: HashMap<Id, Track>,
    fail_history: AtomicBool,
    reject_history_422: AtomicBool,
    recorded_history: Mutex<Vec<NewHistoryEntry>>,
    connect_commands: Arc<Mutex<Vec<SessionCommand>>>,
    transcode_calls: Mutex<Vec<(Id, String, u64)>>,
    cover_fetches: AtomicUsize,
    signed_out: AtomicBool,
}

impl FakeServer {
    fn new() -> Self {
        let mut tracks = HashMap::new();
        tracks.insert(
            Id::from(101),
            sample_track(
                101,
                "Get Lucky",
                true,
                Some(ReplayGain {
                    track_gain_db: 6.0,
                    track_peak: 0.8,
                    album_gain_db: None,
                    album_peak: None,
                }),
            ),
        );
        tracks.insert(
            Id::from(102),
            sample_track(102, "Instant Crush", false, None),
        );
        Self {
            device_id: Id::from(77),
            tracks,
            fail_history: AtomicBool::new(false),
            reject_history_422: AtomicBool::new(false),
            recorded_history: Mutex::new(Vec::new()),
            connect_commands: Arc::new(Mutex::new(Vec::new())),
            transcode_calls: Mutex::new(Vec::new()),
            cover_fetches: AtomicUsize::new(0),
            signed_out: AtomicBool::new(false),
        }
    }
}

struct FakeGateway {
    server: Arc<FakeServer>,
}

struct FakeGatewayFactory {
    server: Arc<FakeServer>,
}

impl GatewayFactory for FakeGatewayFactory {
    fn build(
        &self,
        _base_url: &str,
        _token: Option<&str>,
    ) -> Result<Arc<dyn ServerGateway>, CoreError> {
        Ok(Arc::new(FakeGateway {
            server: Arc::clone(&self.server),
        }))
    }
}

#[async_trait]
impl ServerGateway for FakeGateway {
    async fn info(&self) -> Result<ServerInfo, CoreError> {
        Ok(ServerInfo {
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
                transcoding: true,
                openapi: true,
                analysis: true,
                shared_devices: true,
                jam: true,
            },
        })
    }

    async fn sign_in(
        &self,
        username: &str,
        _password: &str,
        _device_name: &str,
    ) -> Result<SignInResponse, CoreError> {
        Ok(SignInResponse {
            token: "fake-device-token".to_owned(),
            device_id: self.server.device_id,
            user: CurrentUser {
                id: Id::from(1),
                username: username.to_owned(),
                is_admin: false,
            },
        })
    }

    async fn sign_out(&self) -> Result<(), CoreError> {
        self.server.signed_out.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn me(&self) -> Result<CurrentUser, CoreError> {
        Ok(CurrentUser {
            id: Id::from(1),
            username: "alice".to_owned(),
            is_admin: false,
        })
    }

    async fn connect(&self, _player: bool) -> Result<Box<dyn GatewayConnect>, CoreError> {
        Ok(Box::new(FakeConnect::new(
            self.server.device_id,
            Arc::clone(&self.server.connect_commands),
        )))
    }

    async fn artists(&self, _query: &ArtistListQuery) -> Result<Page<Artist>, CoreError> {
        Ok(Page {
            items: Vec::new(),
            total: 0,
            offset: 0,
            limit: 50,
        })
    }

    async fn artist(&self, _id: Id) -> Result<ArtistDetail, CoreError> {
        Err(CoreError::NotFound("artist".to_owned()))
    }

    async fn albums(&self, _query: &ListQuery) -> Result<Page<Album>, CoreError> {
        Ok(Page {
            items: Vec::new(),
            total: 0,
            offset: 0,
            limit: 50,
        })
    }

    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError> {
        let mut tracks: Vec<Track> = self.server.tracks.values().cloned().collect();
        tracks.sort_by_key(|t| t.id.get());
        Ok(AlbumDetail {
            album: Album {
                id,
                library_id: Id::from(1),
                title: "Random Access Memories".to_owned(),
                sort_title: None,
                artists: vec![ArtistRef {
                    id: Id::from(9),
                    name: "Daft Punk".to_owned(),
                }],
                release_date: Some("2013".to_owned()),
                is_compilation: false,
                has_cover: true,
                track_count: 2,
                duration_ms: 480_000,
                musicbrainz_release_id: None,
                musicbrainz_release_group_id: None,
            },
            tracks,
            description: None,
            url: None,
        })
    }

    async fn track(&self, id: Id) -> Result<Track, CoreError> {
        self.server
            .tracks
            .get(&id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("track {id}")))
    }

    async fn search(&self, _query: &SearchQuery) -> Result<SearchResults, CoreError> {
        Ok(SearchResults::default())
    }

    async fn lyrics(&self, id: Id) -> Result<Option<Lyrics>, CoreError> {
        if id == Id::from(101) {
            Ok(Some(Lyrics {
                source: "embedded".to_owned(),
                text: LyricsText::Synced {
                    lines: vec![SyncedLine {
                        start_ms: 1_000,
                        text: "Like the legend of the phoenix".to_owned(),
                    }],
                },
            }))
        } else {
            Ok(None)
        }
    }

    async fn album_cover(
        &self,
        _album_id: Id,
        _size: Option<u32>,
    ) -> Result<CoverPayload, CoreError> {
        self.server.cover_fetches.fetch_add(1, Ordering::SeqCst);
        Ok(CoverPayload {
            content_type: "image/png".to_owned(),
            bytes: Bytes::from_static(&[0x89, b'P', b'N', b'G']),
        })
    }

    async fn playlists(&self, _query: &PageQuery) -> Result<Page<Playlist>, CoreError> {
        Ok(Page {
            items: Vec::new(),
            total: 0,
            offset: 0,
            limit: 50,
        })
    }

    async fn playlist(&self, _id: Id) -> Result<PlaylistDetail, CoreError> {
        Err(CoreError::NotFound("playlist".to_owned()))
    }

    async fn create_playlist(
        &self,
        _name: &str,
        _tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        Err(CoreError::NotFound("playlist".to_owned()))
    }

    async fn rename_playlist(
        &self,
        _id: Id,
        _revision: i64,
        _name: &str,
    ) -> Result<PlaylistDetail, CoreError> {
        Err(CoreError::NotFound("playlist".to_owned()))
    }

    async fn delete_playlist(&self, _id: Id) -> Result<(), CoreError> {
        Ok(())
    }

    async fn add_to_playlist(
        &self,
        _id: Id,
        _revision: i64,
        _tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        Err(CoreError::NotFound("playlist".to_owned()))
    }

    async fn remove_from_playlist(
        &self,
        _id: Id,
        _revision: i64,
        _position: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        Err(CoreError::NotFound("playlist".to_owned()))
    }

    async fn move_in_playlist(
        &self,
        _id: Id,
        _revision: i64,
        _from: usize,
        _to: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        Err(CoreError::NotFound("playlist".to_owned()))
    }

    async fn record_history(
        &self,
        entries: &[NewHistoryEntry],
    ) -> Result<HistoryReceipt, CoreError> {
        if self.server.reject_history_422.load(Ordering::SeqCst) {
            return Err(CoreError::Validation("bad entry".to_owned()));
        }
        if self.server.fail_history.load(Ordering::SeqCst) {
            return Err(CoreError::Disconnected("offline".to_owned()));
        }
        if let Ok(mut guard) = self.server.recorded_history.lock() {
            guard.extend_from_slice(entries);
        }
        Ok(HistoryReceipt {
            recorded: u32::try_from(entries.len()).unwrap_or(u32::MAX),
            skipped: 0,
        })
    }

    async fn history(&self, _query: &PageQuery) -> Result<Page<HistoryEntry>, CoreError> {
        Ok(Page {
            items: Vec::new(),
            total: 0,
            offset: 0,
            limit: 50,
        })
    }

    async fn stream(&self, track_id: Id, _offset: u64) -> Result<AudioSource, CoreError> {
        Ok(AudioSource {
            track_id,
            content_type: Some("audio/flac".to_owned()),
            content_length: Some(0),
            start_ms: 0,
            replay_gain: None,
            reader: Box::new(EmptyReader),
        })
    }

    async fn transcode(
        &self,
        track_id: Id,
        profile: &str,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError> {
        if let Ok(mut guard) = self.server.transcode_calls.lock() {
            guard.push((track_id, profile.to_owned(), start_ms));
        }
        Ok(AudioSource {
            track_id,
            content_type: Some("audio/ogg; codecs=opus".to_owned()),
            content_length: None,
            start_ms,
            replay_gain: None,
            reader: Box::new(EmptyReader),
        })
    }
}

fn sample_track(id: i64, title: &str, has_lyrics: bool, replay_gain: Option<ReplayGain>) -> Track {
    Track {
        id: Id::from(id),
        library_id: Id::from(1),
        title: title.to_owned(),
        artists: vec![ArtistRef {
            id: Id::from(9),
            name: "Daft Punk".to_owned(),
        }],
        credits: Vec::new(),
        album: Some(AlbumRef {
            id: Id::from(55),
            title: "Random Access Memories".to_owned(),
        }),
        track_number: Some(1),
        disc_number: Some(1),
        duration_ms: 240_000,
        format: "flac".to_owned(),
        bitrate_kbps: Some(900),
        sample_rate_hz: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        genres: vec!["Funk".to_owned()],
        isrc: None,
        musicbrainz_recording_id: None,
        musicbrainz_track_id: None,
        replay_gain,
        has_lyrics,
    }
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    pred()
}

fn wait_for_cover_ready(
    events: &claveso_core::EventSubscription,
    target: claveso_core::RequestId,
) -> Option<std::path::PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(Event::CoverReady {
            request_id, path, ..
        }) = events.recv_timeout(Duration::from_millis(50))
            && request_id == target
        {
            return Some(path);
        }
    }
    None
}

struct TestHarness {
    core: claveso_core::CoreHandle,
    server: Arc<FakeServer>,
    audio: Arc<FakeAudioBackend>,
    secrets: Arc<InMemorySecretStore>,
    profile_id: ProfileId,
}

fn start_signed_in_core(root: &std::path::Path) -> Result<TestHarness, CoreError> {
    let server = Arc::new(FakeServer::new());
    let audio = Arc::new(FakeAudioBackend::default());
    let secrets = Arc::new(InMemorySecretStore::default());

    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .device_name("MacBook (TUI)")
        .build()?;
    let adapters = PlatformAdapters::builder()
        .audio(Arc::clone(&audio) as Arc<dyn AudioBackend>)
        .secrets(Arc::clone(&secrets) as Arc<dyn SecretStore>)
        .gateway_factory(Arc::new(FakeGatewayFactory {
            server: Arc::clone(&server),
        }))
        .build();

    let core = Core::start(config, adapters)?;
    let profile_id = ProfileId::new("home")?;
    let _ = core.dispatch(Command::SignIn {
        profile_id: profile_id.clone(),
        label: "Home".to_owned(),
        base_url: "https://music.example.com".to_owned(),
        username: "alice".to_owned(),
        password: SecretString::new("password123"),
        device_name: None,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(core.snapshot().auth, AuthState::SignedIn { .. })
            && core.snapshot().connect.status == ConnectStatus::Connected
    }));
    Ok(TestHarness {
        core,
        server,
        audio,
        secrets,
        profile_id,
    })
}

#[test]
fn sign_in_playback_transfer_and_sign_out_flow() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-e2e-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let secret_key = SecretKey::new(h.profile_id, ClientFlavor::Tui);
    assert_eq!(
        h.secrets.get(&secret_key)?.as_deref(),
        Some("fake-device-token")
    );

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.audio.loaded_tracks() == vec![Id::from(101)]
            && h.audio.prefetched_tracks() == vec![Id::from(102)]
            && h.core.snapshot().now_playing.lyrics.is_some()
    }));
    let gain = h.audio.last_gain().unwrap_or(0.0);
    assert!((gain - 1.25).abs() < 1e-3);

    let stops_before = h.audio.stop_count.load(Ordering::SeqCst);
    let _ = h.core.dispatch(Command::TransferTo {
        device_id: Id::from(999),
    });
    assert!(wait_until(Duration::from_secs(3), || {
        !h.core.snapshot().playback.is_active_player
            && h.audio.stop_count.load(Ordering::SeqCst) > stops_before
    }));

    let _ = h.core.dispatch(Command::SignOut);
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(h.core.snapshot().auth, AuthState::SignedOut)
    }));
    assert!(h.server.signed_out.load(Ordering::SeqCst));
    assert_eq!(h.secrets.get(&secret_key)?, None);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn cover_cache_deduplicates_and_offline_history_queues() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-e2e-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();

    let cover_req_1 = h.core.dispatch(Command::LoadCover {
        album_id: Id::from(55),
        size: Some(256),
    });
    let cover_path_1 = wait_for_cover_ready(&events, cover_req_1);
    assert!(cover_path_1.as_ref().is_some_and(|p| p.is_file()));

    let cover_req_2 = h.core.dispatch(Command::LoadCover {
        album_id: Id::from(55),
        size: Some(256),
    });
    assert!(wait_for_cover_ready(&events, cover_req_2).is_some());
    assert_eq!(h.server.cover_fetches.load(Ordering::SeqCst), 1);

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.server.fail_history.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(25));
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.audio.loaded_tracks() == vec![Id::from(101), Id::from(102)]
            && h.core.snapshot().pending_history_count == 1
    }));

    h.server.fail_history.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(25));
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(102),
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.server
            .recorded_history
            .lock()
            .is_ok_and(|g| g.iter().any(|entry| entry.track_id == Id::from(102)))
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn auto_restore_and_media_commands_work_across_restart() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-restore-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let secrets = Arc::clone(&h.secrets);
    let server = Arc::clone(&h.server);
    h.core.shutdown();

    let media = Arc::new(FakeMediaControls::default());
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .device_name("MacBook (TUI)")
        .build()?;
    let adapters = PlatformAdapters::builder()
        .secrets(secrets as Arc<dyn SecretStore>)
        .media_controls(Arc::clone(&media) as Arc<dyn MediaControls>)
        .gateway_factory(Arc::new(FakeGatewayFactory {
            server: Arc::clone(&server),
        }))
        .build();

    let restored = Core::start(config, adapters)?;
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(
            restored.snapshot().auth,
            AuthState::SignedIn {
                device_id: Some(id),
                ..
            } if id == Id::from(77)
        ) && restored.snapshot().connect.status == ConnectStatus::Connected
    }));

    media.emit(MediaCommand::Next);
    assert!(wait_until(Duration::from_secs(3), || {
        server
            .connect_commands
            .lock()
            .is_ok_and(|g| g.contains(&SessionCommand::Next))
    }));

    restored.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn transcode_seek_preserves_listen_and_drift_reports_selectively() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-seek-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        },
    });
    assert!(wait_until(Duration::from_secs(2), || {
        matches!(
            h.core.snapshot().playback.audio_quality,
            AudioQuality::Transcode { .. }
        )
    }));

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    std::thread::sleep(Duration::from_millis(25));
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 45_000,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.server.transcode_calls.lock().is_ok_and(|g| {
            g.iter().any(|(id, prof, ms)| {
                *id == Id::from(101) && prof == "opus-128" && (45_000..=46_000).contains(ms)
            })
        })
    }));
    assert_eq!(h.core.snapshot().pending_history_count, 0);
    assert!(
        h.server.recorded_history.lock().is_ok_and(|g| g.is_empty()),
        "transcode seek must not emit a fake Skip history entry"
    );

    h.audio.emit(AudioEvent::Position {
        track_id: Id::from(101),
        position_ms: 46_000,
    });
    std::thread::sleep(Duration::from_millis(40));
    assert!(
        h.server.connect_commands.lock().is_ok_and(|g| {
            !g.iter()
                .any(|c| matches!(c, SessionCommand::PlayerReport { .. }))
        }),
        "small drift below threshold must not send PlayerReport"
    );

    h.audio.emit(AudioEvent::Position {
        track_id: Id::from(101),
        position_ms: 50_000,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.server.connect_commands.lock().is_ok_and(|g| {
            g.contains(&SessionCommand::PlayerReport {
                index: 0,
                position_ms: 50_000,
                buffering: false,
            })
        })
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn flush_history_ignores_backoff_and_drops_422_poison_batch() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-flush-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.server.fail_history.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(25));
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.core.snapshot().pending_history_count == 1
    }));

    h.server.fail_history.store(false, Ordering::SeqCst);
    let _ = h.core.dispatch(Command::FlushHistory);
    assert!(wait_until(Duration::from_secs(3), || {
        h.core.snapshot().pending_history_count == 0
    }));

    h.server.reject_history_422.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(25));
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(102),
    });
    assert!(wait_until(Duration::from_secs(3), || {
        h.core.snapshot().pending_history_count == 0
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}
