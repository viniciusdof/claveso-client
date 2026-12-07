use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use claveso_core::protocol::{
    Album, AlbumDetail, AlbumRef, Artist, ArtistDetail, ArtistListQuery, ArtistRef, ConnectDevice,
    CurrentUser, DeviceStatus, HistoryEntry, HistoryReceipt, Id, Invitations, ListQuery, Lyrics,
    LyricsText, NewHistoryEntry, Page, PageQuery, Playback, Playlist, PlaylistDetail,
    PlaylistEntry, SearchQuery, SearchResults, ServerFeatures, ServerInfo, SessionCommand,
    SessionState, SignInResponse, SyncedLine, Track, TranscodeProfile,
};
use claveso_core::{
    AudioSource, AudioStreamReader, ClientFlavor, ConnectState, Core, CoreConfig, CoreError,
    CoreHandle, CoverPayload, GatewayConnect, GatewayFactory, InMemorySecretStore,
    PlatformAdapters, SdkConnectStatus, ServerGateway,
};
use opentui::testing::TestApp;
use tokio::sync::watch;

use crate::theme::ThemeVariant;
use crate::{CoreWakeup, build_wakeup, ui};

struct EmptyReader;

impl AudioStreamReader for EmptyReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        Ok(None)
    }
}

struct FakeConnect {
    tx: watch::Sender<ConnectState>,
    commands: Arc<Mutex<Vec<SessionCommand>>>,
}

#[async_trait]
impl GatewayConnect for FakeConnect {
    fn state(&self) -> ConnectState {
        self.tx.borrow().clone()
    }

    fn subscribe(&self) -> watch::Receiver<ConnectState> {
        self.tx.subscribe()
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
                SessionCommand::TransferTo { device_id } => {
                    state.session.active_device = Some(device_id);
                }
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
                _ => {}
            }
        });
        Ok(())
    }
}

struct FakeServer {
    playlists: Mutex<Vec<Playlist>>,
    next_pl_id: Mutex<i64>,
    connect_commands: Arc<Mutex<Vec<SessionCommand>>>,
}

impl FakeServer {
    fn new() -> Self {
        Self {
            playlists: Mutex::new(vec![Playlist {
                id: Id::from(300),
                name: "Favorites".to_owned(),
                track_count: Some(1),
                duration_ms: Some(240_000),
                revision: 1,
                created_at: 1,
                updated_at: 1,
                rules: None,
            }]),
            next_pl_id: Mutex::new(301),
            connect_commands: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn sample_album() -> Album {
        Album {
            id: Id::from(55),
            library_id: Id::from(1),
            title: "Discovery".to_owned(),
            sort_title: None,
            artists: vec![ArtistRef {
                id: Id::from(10),
                name: "Daft Punk".to_owned(),
            }],
            release_date: Some("2001".to_owned()),
            is_compilation: false,
            has_cover: false,
            track_count: 2,
            duration_ms: 480_000,
            musicbrainz_release_id: None,
            musicbrainz_release_group_id: None,
        }
    }

    fn second_album() -> Album {
        Album {
            id: Id::from(56),
            library_id: Id::from(1),
            title: "Homework".to_owned(),
            sort_title: None,
            artists: vec![ArtistRef {
                id: Id::from(10),
                name: "Daft Punk".to_owned(),
            }],
            release_date: Some("1997".to_owned()),
            is_compilation: false,
            has_cover: false,
            track_count: 1,
            duration_ms: 429_000,
            musicbrainz_release_id: None,
            musicbrainz_release_group_id: None,
        }
    }

    fn second_album_track() -> Track {
        Track {
            id: Id::from(103),
            library_id: Id::from(1),
            title: "Around the World".to_owned(),
            artists: vec![ArtistRef {
                id: Id::from(10),
                name: "Daft Punk".to_owned(),
            }],
            credits: Vec::new(),
            album: Some(AlbumRef {
                id: Id::from(56),
                title: "Homework".to_owned(),
            }),
            track_number: Some(1),
            disc_number: Some(1),
            duration_ms: 429_000,
            format: "flac".to_owned(),
            bitrate_kbps: Some(900),
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            genres: vec!["House".to_owned()],
            isrc: None,
            musicbrainz_recording_id: None,
            musicbrainz_track_id: None,
            replay_gain: None,
            has_lyrics: false,
        }
    }

    fn sample_tracks() -> Vec<Track> {
        vec![
            Track {
                id: Id::from(101),
                library_id: Id::from(1),
                title: "Get Lucky".to_owned(),
                artists: vec![ArtistRef {
                    id: Id::from(10),
                    name: "Daft Punk".to_owned(),
                }],
                credits: Vec::new(),
                album: Some(AlbumRef {
                    id: Id::from(55),
                    title: "Discovery".to_owned(),
                }),
                track_number: Some(1),
                disc_number: Some(1),
                duration_ms: 240_000,
                format: "flac".to_owned(),
                bitrate_kbps: Some(900),
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                genres: vec!["Electronic".to_owned()],
                isrc: None,
                musicbrainz_recording_id: None,
                musicbrainz_track_id: None,
                replay_gain: None,
                has_lyrics: true,
            },
            Track {
                id: Id::from(102),
                library_id: Id::from(1),
                title: "Instant Crush".to_owned(),
                artists: vec![ArtistRef {
                    id: Id::from(10),
                    name: "Daft Punk".to_owned(),
                }],
                credits: Vec::new(),
                album: Some(AlbumRef {
                    id: Id::from(55),
                    title: "Discovery".to_owned(),
                }),
                track_number: Some(2),
                disc_number: Some(1),
                duration_ms: 240_000,
                format: "flac".to_owned(),
                bitrate_kbps: Some(900),
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                genres: vec!["Electronic".to_owned()],
                isrc: None,
                musicbrainz_recording_id: None,
                musicbrainz_track_id: None,
                replay_gain: None,
                has_lyrics: false,
            },
        ]
    }
}

struct FakeGateway {
    server: Arc<FakeServer>,
}

struct FakeFactory {
    server: Arc<FakeServer>,
}

impl GatewayFactory for FakeFactory {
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
            token: "tok-tui-test".to_owned(),
            user: CurrentUser {
                id: Id::from(1),
                username: username.to_owned(),
                is_admin: false,
            },
            device_id: Id::from(77),
        })
    }

    async fn me(&self) -> Result<CurrentUser, CoreError> {
        Ok(CurrentUser {
            id: Id::from(1),
            username: "vinicius".to_owned(),
            is_admin: false,
        })
    }

    async fn sign_out(&self) -> Result<(), CoreError> {
        Ok(())
    }

    async fn connect(&self, player: bool) -> Result<Box<dyn GatewayConnect>, CoreError> {
        let initial = ConnectState {
            status: SdkConnectStatus::Connected,
            device_id: Id::from(77),
            session: SessionState::default(),
            devices: vec![
                ConnectDevice {
                    id: Id::from(77),
                    name: "MacBook (TUI)".to_owned(),
                    player,
                    user_id: Id::from(1),
                    shared: false,
                    status: DeviceStatus::InSession,
                },
                ConnectDevice {
                    id: Id::from(88),
                    name: "Living Room Speaker".to_owned(),
                    player: true,
                    user_id: Id::from(1),
                    shared: true,
                    status: DeviceStatus::InSession,
                },
            ],
            clock_offset_ms: 0,
            invitations: Invitations::default(),
        };
        let (tx, _rx) = watch::channel(initial);
        Ok(Box::new(FakeConnect {
            tx,
            commands: Arc::clone(&self.server.connect_commands),
        }))
    }

    async fn artists(&self, _query: &ArtistListQuery) -> Result<Page<Artist>, CoreError> {
        Ok(Page {
            items: vec![Artist {
                id: Id::from(10),
                name: "Daft Punk".to_owned(),
                sort_name: None,
                musicbrainz_id: None,
            }],
            total: 1,
            limit: 50,
            offset: 0,
        })
    }

    async fn artist(&self, _id: Id) -> Result<ArtistDetail, CoreError> {
        Ok(ArtistDetail {
            artist: Artist {
                id: Id::from(10),
                name: "Daft Punk".to_owned(),
                sort_name: None,
                musicbrainz_id: None,
            },
            albums: vec![FakeServer::sample_album()],
            bio: Some("French electronic duo.".to_owned()),
            url: None,
        })
    }

    async fn albums(&self, _query: &ListQuery) -> Result<Page<Album>, CoreError> {
        Ok(Page {
            items: vec![FakeServer::sample_album(), FakeServer::second_album()],
            total: 2,
            limit: 50,
            offset: 0,
        })
    }

    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError> {
        if id == Id::from(56) {
            return Ok(AlbumDetail {
                album: FakeServer::second_album(),
                tracks: vec![FakeServer::second_album_track()],
                description: None,
                url: None,
            });
        }
        Ok(AlbumDetail {
            album: FakeServer::sample_album(),
            tracks: FakeServer::sample_tracks(),
            description: None,
            url: None,
        })
    }

    async fn track(&self, id: Id) -> Result<Track, CoreError> {
        if id == Id::from(103) {
            return Ok(FakeServer::second_album_track());
        }
        FakeServer::sample_tracks()
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| CoreError::NotFound("track".to_owned()))
    }

    async fn search(&self, _query: &SearchQuery) -> Result<SearchResults, CoreError> {
        Ok(SearchResults {
            artists: Vec::new(),
            albums: vec![FakeServer::sample_album()],
            tracks: vec![FakeServer::sample_tracks()[0].clone()],
        })
    }

    async fn lyrics(&self, track_id: Id) -> Result<Option<Lyrics>, CoreError> {
        if track_id == Id::from(101) {
            Ok(Some(Lyrics {
                source: "sidecar".to_owned(),
                text: LyricsText::Synced {
                    lines: vec![
                        SyncedLine {
                            start_ms: 0,
                            text: "We're up all night".to_owned(),
                        },
                        SyncedLine {
                            start_ms: 10_000,
                            text: "To get lucky".to_owned(),
                        },
                    ],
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
        Err(CoreError::NotFound("cover".to_owned()))
    }

    async fn playlists(&self, _query: &PageQuery) -> Result<Page<Playlist>, CoreError> {
        let items = self.server.playlists.lock().map_or_default(|g| g.clone());
        let total = i64::try_from(items.len()).unwrap_or(0);
        Ok(Page {
            items,
            total,
            limit: 50,
            offset: 0,
        })
    }

    async fn playlist(&self, id: Id) -> Result<PlaylistDetail, CoreError> {
        let pl = self
            .server
            .playlists
            .lock()
            .ok()
            .and_then(|g| g.iter().find(|p| p.id == id).cloned())
            .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))?;
        Ok(PlaylistDetail {
            playlist: pl,
            entries: vec![PlaylistEntry {
                position: 0,
                track_id: Id::from(101),
                track: Some(FakeServer::sample_tracks()[0].clone()),
            }],
        })
    }

    async fn create_playlist(
        &self,
        name: &str,
        _tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        let id = {
            let mut next = self
                .server
                .next_pl_id
                .lock()
                .map_err(|_| CoreError::Storage("lock".to_owned()))?;
            let id = Id::from(*next);
            *next += 1;
            id
        };
        let pl = Playlist {
            id,
            name: name.to_owned(),
            track_count: Some(0),
            duration_ms: Some(0),
            revision: 1,
            created_at: 1,
            updated_at: 1,
            rules: None,
        };
        if let Ok(mut guard) = self.server.playlists.lock() {
            guard.push(pl.clone());
        }
        Ok(PlaylistDetail {
            playlist: pl,
            entries: Vec::new(),
        })
    }

    async fn rename_playlist(
        &self,
        id: Id,
        revision: i64,
        name: &str,
    ) -> Result<PlaylistDetail, CoreError> {
        let mut guard = self
            .server
            .playlists
            .lock()
            .map_err(|_| CoreError::Storage("lock".to_owned()))?;
        let pl = guard
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))?;
        if pl.revision != revision {
            return Err(CoreError::Validation("revision_conflict".to_owned()));
        }
        pl.name = name.to_owned();
        pl.revision += 1;
        Ok(PlaylistDetail {
            playlist: pl.clone(),
            entries: Vec::new(),
        })
    }

    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.server.playlists.lock() {
            guard.retain(|p| p.id != id);
        }
        Ok(())
    }

    async fn add_to_playlist(
        &self,
        id: Id,
        revision: i64,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        {
            let mut guard = self
                .server
                .playlists
                .lock()
                .map_err(|_| CoreError::Storage("lock".to_owned()))?;
            let pl = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))?;
            if pl.revision != revision {
                return Err(CoreError::Validation("revision_conflict".to_owned()));
            }
            pl.revision += 1;
            if let Some(count) = pl.track_count.as_mut() {
                *count += i64::try_from(tracks.len()).unwrap_or(0);
            }
        }
        self.playlist(id).await
    }

    async fn remove_from_playlist(
        &self,
        id: Id,
        revision: i64,
        _position: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        {
            let mut guard = self
                .server
                .playlists
                .lock()
                .map_err(|_| CoreError::Storage("lock".to_owned()))?;
            let pl = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))?;
            if pl.revision != revision {
                return Err(CoreError::Validation("revision_conflict".to_owned()));
            }
            pl.revision += 1;
        }
        self.playlist(id).await
    }

    async fn move_in_playlist(
        &self,
        id: Id,
        revision: i64,
        _from: usize,
        _to: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        {
            let mut guard = self
                .server
                .playlists
                .lock()
                .map_err(|_| CoreError::Storage("lock".to_owned()))?;
            let pl = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))?;
            if pl.revision != revision {
                return Err(CoreError::Validation("revision_conflict".to_owned()));
            }
            pl.revision += 1;
        }
        self.playlist(id).await
    }

    async fn history(&self, _query: &PageQuery) -> Result<Page<HistoryEntry>, CoreError> {
        Ok(Page {
            items: Vec::new(),
            total: 0,
            limit: 50,
            offset: 0,
        })
    }

    async fn record_history(
        &self,
        entries: &[NewHistoryEntry],
    ) -> Result<HistoryReceipt, CoreError> {
        Ok(HistoryReceipt {
            recorded: u32::try_from(entries.len()).unwrap_or(0),
            skipped: 0,
        })
    }

    async fn stream(&self, track_id: Id, _offset_bytes: u64) -> Result<AudioSource, CoreError> {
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
        _profile: &str,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError> {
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

fn capture_text(app: &TestApp) -> String {
    let cap = app.render();
    (0..36)
        .map(|row| cap.row(row))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_frame(app: &TestApp, timeout: Duration, mut pred: impl FnMut(&str) -> bool) -> String {
    let deadline = Instant::now() + timeout;
    let mut last = String::new();
    while Instant::now() < deadline {
        app.advance(Duration::from_millis(10));
        last = capture_text(app);
        if pred(&last) {
            return last;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    last
}

fn mount_test_tui(remote_mode: bool) -> Result<(TestApp, CoreHandle, Arc<FakeServer>), CoreError> {
    let app = TestApp::new(120, 36);
    let server = Arc::new(FakeServer::new());
    let config = CoreConfig::builder(ClientFlavor::Tui, "/tmp/tui-data", "/tmp/tui-cache")
        .player_mode(!remote_mode)
        .build()?;
    let (wakeup, pending) = build_wakeup(app.proxy());
    let adapters = PlatformAdapters::builder()
        .secrets(Arc::new(InMemorySecretStore::default()))
        .gateway_factory(Arc::new(FakeFactory {
            server: Arc::clone(&server),
        }))
        .on_wake(wakeup)
        .build();
    let core = Core::start_in_memory(config, adapters)?;
    let tui = ui::mount_ui(&app, core.clone(), remote_mode, ThemeVariant::Dark);
    let msg_tui = std::rc::Rc::clone(&tui);
    let msg_pending = Arc::clone(&pending);
    app.on_message(move |_cx, _: &CoreWakeup| {
        msg_pending.store(false, Ordering::Release);
        msg_tui.sync_from_core();
    });
    Ok((app, core, server))
}

#[test]
fn signed_out_login_browse_play_lyrics_queue_and_devices_flow() -> Result<(), CoreError> {
    let (app, core, server) = mount_test_tui(false)?;

    let screen = capture_text(&app);
    assert!(
        screen.contains("Sign In to Claveso"),
        "expected login dialog on startup:\n{screen}"
    );

    app.type_text("http://127.0.0.1:3000");
    app.press("tab");
    app.type_text("vinicius");
    app.press("tab");
    app.type_text("secret");
    app.press("enter");

    let home = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Connected") && s.contains("Discovery")
    });
    assert!(
        home.contains("Connected") && home.contains("Discovery"),
        "expected Home with Discovery album after login:\n{home}"
    );

    app.press("enter");
    let album_screen = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    assert!(
        album_screen.contains("Get Lucky"),
        "expected album detail tracks:\n{album_screen}"
    );

    app.press("enter");
    let playing = wait_frame(&app, Duration::from_secs(3), |s| s.contains("[Pause]"));
    assert!(
        playing.contains("[Pause]") && playing.contains("Get Lucky"),
        "expected player bar to show active track:\n{playing}"
    );

    app.press("shift+l");
    let lyrics = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("We're up all night")
    });
    assert!(
        lyrics.contains("We're up all night"),
        "expected synced lyrics overlay:\n{lyrics}"
    );
    app.press("escape");

    app.press("shift+q");
    let queue = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Queue (2)"));
    assert!(
        queue.contains("Queue (2)"),
        "expected Queue modal:\n{queue}"
    );
    app.press("escape");

    app.press("shift+d");
    let devices = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Living Room Speaker")
    });
    assert!(
        devices.contains("Living Room Speaker"),
        "expected Connect Devices modal:\n{devices}"
    );
    app.press("j");
    app.press("enter");
    let transferred = wait_frame(&app, Duration::from_secs(2), |_| {
        server.connect_commands.lock().is_ok_and(|g| {
            g.contains(&SessionCommand::TransferTo {
                device_id: Id::from(88),
            })
        })
    });
    assert_ne!(transferred, "");

    core.shutdown();
    Ok(())
}

#[test]
fn search_playlists_crud_and_remote_mode_work() -> Result<(), CoreError> {
    let (app, core, _server) = mount_test_tui(true)?;

    let initial = capture_text(&app);
    assert!(
        initial.contains("REMOTE"),
        "expected REMOTE badge in top bar:\n{initial}"
    );

    app.type_text("http://127.0.0.1:3000");
    app.press("tab");
    app.type_text("vinicius");
    app.press("tab");
    app.type_text("secret");
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Connected"));

    app.press("/");
    app.type_text("Lucky");
    app.press("enter");
    let searched = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Track  Get Lucky")
    });
    assert!(
        searched.contains("Track  Get Lucky"),
        "expected search results:\n{searched}"
    );

    app.press("4");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Favorites"));
    app.press("n");
    app.type_text("Roadtrip");
    app.press("enter");
    let created = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Roadtrip"));
    assert!(
        created.contains("Roadtrip"),
        "expected newly created playlist:\n{created}"
    );

    app.press("j");
    app.press("r");
    for _ in 0.."Roadtrip".len() {
        app.press("backspace");
    }
    app.type_text("Weekend");
    app.press("enter");
    let renamed = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Weekend") && !s.contains("Roadtrip")
    });
    assert!(
        renamed.contains("Weekend") && !renamed.contains("Roadtrip"),
        "expected renamed playlist:\n{renamed}"
    );

    app.press("d");
    let deleted = wait_frame(&app, Duration::from_secs(3), |s| !s.contains("Weekend"));
    assert!(
        !deleted.contains("Weekend") && deleted.contains("1 playlists"),
        "expected deleted playlist:\n{deleted}"
    );

    app.press("t");
    app.press("6");
    let settings = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("terminal-light")
    });
    assert!(
        settings.contains("terminal-light"),
        "expected toggled light theme in settings:\n{settings}"
    );

    core.shutdown();
    Ok(())
}

#[test]
fn back_navigation_detail_tabs_and_playlist_revisions_work() -> Result<(), CoreError> {
    let (app, core, _server) = mount_test_tui(false)?;

    app.type_text("http://127.0.0.1:3000");
    app.press("tab");
    app.type_text("vinicius");
    app.press("tab");
    app.type_text("secret");
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Connected") && s.contains("Discovery")
    });

    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("[Pause]"));

    app.press("2");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Homework"));
    app.press("j");
    app.press("enter");
    let homework = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Around the World")
    });
    assert!(
        homework.contains("Around the World"),
        "expected Homework track list:\n{homework}"
    );

    app.press("shift+tab");
    app.press("shift+tab");
    let credits = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Track:   Around the World")
    });
    assert!(
        credits.contains("Track:   Around the World"),
        "expected Credits tab to show viewed album's track, not now-playing album:\n{credits}"
    );

    app.press("backspace");
    app.press("backspace");
    let back_to_discovery =
        wait_frame(&app, Duration::from_secs(3), |s| s.contains("1. Get Lucky"));
    assert!(
        back_to_discovery.contains("1. Get Lucky"),
        "expected navigating back to Discovery to reload its tracks:\n{back_to_discovery}"
    );

    app.press("a");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Favorites"));
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Playlist updated")
    });

    app.press("4");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Favorites"));
    app.press("r");
    for _ in 0.."Favorites".len() {
        app.press("backspace");
    }
    app.type_text("Top Picks");
    app.press("enter");
    let renamed = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Top Picks") && !s.contains("revision_conflict")
    });
    assert!(
        renamed.contains("Top Picks"),
        "expected rename after add to use updated revision:\n{renamed}"
    );

    core.shutdown();
    Ok(())
}
