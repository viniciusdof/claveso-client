//! Offline orchestration tests for `claveso-core`.

use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use claveso_core::i18n::Locale;
use claveso_core::protocol::{
    AutoplaySeed, Favorite, FavoriteKind, Id, Invitation, Invitations, MemberRole, Playback,
    Related, Repeat, ReplayGain, SessionCommand, SessionMember, SessionState, TranscodeProfile,
    Waveform,
};
use claveso_core::testing::{
    FakeAudioBackend, FakeMediaControls, FakeServer, Fixtures, ManualClock, album, album_detail,
    artist, artist_ref, playlist, synced_lyrics, track,
};
use claveso_core::theme::ThemeVariant;
use claveso_core::{
    AudioBackend, AudioEvent, AudioQuality, AuthState, ClientFlavor, Command, ConnectStatus, Core,
    CoreConfig, CoreError, CoreHandle, Event, InMemorySecretStore, LibraryFilter, MAX_PREAMP_DB,
    MediaCommand, MediaControls, OutputDevice, OutputKind, PlatformAdapters, PlaylistExt,
    ProfileId, ReplayGainMode, SecretKey, SecretStore, SecretString, page_query, tracks_query,
};
use uuid::Uuid;

fn fixtures() -> Fixtures {
    let daft_punk = artist_ref(9, "Daft Punk");
    let ram = album(55, "Random Access Memories", &daft_punk);
    let get_lucky = claveso_core::protocol::Track {
        has_lyrics: true,
        replay_gain: Some(ReplayGain {
            track_gain_db: 6.0,
            track_peak: Some(0.8),
            album_gain_db: None,
            album_peak: None,
        }),
        ..track(101, "Get Lucky", &ram)
    };
    let instant_crush = track(102, "Instant Crush", &ram);
    let favorite = get_lucky.clone();
    let device_id = Id::from(77);
    Fixtures {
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
        album_details: vec![album_detail(ram, vec![get_lucky, instant_crush])],
        lyrics: [(
            Id::from(101),
            synced_lyrics(&[(1_000, "Like the legend of the phoenix")]),
        )]
        .into(),
        waveforms: [
            (
                Id::from(101),
                Waveform {
                    peaks: vec![10, 20, 30, 40],
                },
            ),
            (
                Id::from(102),
                Waveform {
                    peaks: vec![50, 60],
                },
            ),
        ]
        .into(),
        favorites: vec![Favorite::Track { track: favorite }],
        ..Fixtures::default()
    }
}

const PATIENCE: Duration = Duration::from_secs(20);

fn wait_until(mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + PATIENCE;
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
    let deadline = Instant::now() + PATIENCE;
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
    media: Arc<FakeMediaControls>,
    clock: Arc<ManualClock>,
    secrets: Arc<InMemorySecretStore>,
    profile_id: ProfileId,
}

impl TestHarness {
    fn finish_current_step(&self) {
        let events = self.core.subscribe();
        let request = self.core.dispatch(Command::LoadGenres);
        assert!(
            wait_event(
                &events,
                |e| matches!(e, Event::GenresLoaded { request_id, .. } if *request_id == request)
            )
            .is_some()
        );
    }

    fn listen_for(&self, ms: i64) {
        self.finish_current_step();
        self.clock.advance(ms);
    }

    fn apply_pending_replies(&self) {
        assert!(wait_until(|| self.core.replies_in_flight() == 0));
    }
}

fn start_signed_in_core(root: &std::path::Path) -> Result<TestHarness, CoreError> {
    start_signed_in_core_with(root, None)
}

fn start_signed_in_core_with(
    root: &std::path::Path,
    settings_file: Option<std::path::PathBuf>,
) -> Result<TestHarness, CoreError> {
    start_signed_in_core_on(root, FakeServer::new(fixtures()), settings_file)
}

fn start_signed_in_core_on(
    root: &std::path::Path,
    server: Arc<FakeServer>,
    settings_file: Option<std::path::PathBuf>,
) -> Result<TestHarness, CoreError> {
    let audio = Arc::new(FakeAudioBackend::default());
    let media = Arc::new(FakeMediaControls::default());
    let clock = ManualClock::new();
    server.use_clock(&clock);
    let core_clock = Arc::clone(&clock);
    let secrets = Arc::new(InMemorySecretStore::default());

    let mut builder = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .device_name("MacBook (TUI)");
    if let Some(path) = settings_file {
        builder = builder.settings_file(path);
    }
    let config = builder.build()?;
    let adapters = PlatformAdapters::builder(Arc::clone(&secrets) as Arc<dyn SecretStore>)
        .audio(Arc::clone(&audio) as Arc<dyn AudioBackend>)
        .media_controls(Arc::clone(&media) as Arc<dyn MediaControls>)
        .clock(move || core_clock.now_ms())
        .gateway_factory(server.factory())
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
    assert!(wait_until(|| {
        matches!(core.snapshot().auth, AuthState::SignedIn { .. })
            && core.snapshot().connect.status == ConnectStatus::Connected
    }));
    Ok(TestHarness {
        core,
        server,
        audio,
        media,
        clock,
        secrets,
        profile_id,
    })
}

#[test]
fn waveform_follows_the_current_track_and_clears_with_the_session() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-waveform-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
            && snap
                .now_playing
                .waveform
                .as_ref()
                .is_some_and(|w| w.peaks == vec![10, 20, 30, 40])
    }));

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 1,
    });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(102))
            && snap
                .now_playing
                .waveform
                .as_ref()
                .is_some_and(|w| w.peaks == vec![50, 60])
    }));

    let _ = h.core.dispatch(Command::SignOut);
    assert!(wait_until(|| {
        matches!(h.core.snapshot().auth, AuthState::SignedOut)
            && h.core.snapshot().now_playing.waveform.is_none()
    }));
    assert_eq!(h.server.waveform_fetches.load(Ordering::SeqCst), 2);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn disabling_the_waveform_drops_a_reply_still_in_flight() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-waveoff-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    h.server.hold_waveform.store(true, Ordering::SeqCst);

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
            && h.server.waveform_fetches.load(Ordering::SeqCst) == 1
    }));

    let _ = h.core.dispatch(Command::SetWaveform { enabled: false });
    assert!(wait_until(|| { !h.core.snapshot().ui.waveform }));
    h.server.release_waveform.add_permits(1);
    h.apply_pending_replies();
    let snap = h.core.snapshot();
    assert!(
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
    );
    assert!(snap.now_playing.waveform.is_none());
    assert!(!snap.ui.waveform);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn a_stale_waveform_reply_does_not_replace_the_current_track() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-stalewave-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    h.server.hold_waveform.store(true, Ordering::SeqCst);

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
            && h.server.waveform_fetches.load(Ordering::SeqCst) == 1
    }));

    h.server.hold_waveform.store(false, Ordering::SeqCst);
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 1,
    });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(102))
            && snap
                .now_playing
                .waveform
                .as_ref()
                .is_some_and(|w| w.peaks == vec![50, 60])
    }));

    h.server.release_waveform.add_permits(1);
    h.apply_pending_replies();
    let snap = h.core.snapshot();
    assert!(
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(102))
    );
    assert_eq!(
        snap.now_playing
            .waveform
            .as_ref()
            .map(|w| w.peaks.as_slice()),
        Some([50, 60].as_slice())
    );
    assert_eq!(h.server.waveform_fetches.load(Ordering::SeqCst), 2);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn waveform_setting_gates_loading_and_clears_the_current_shape() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-wavesetting-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    fs::create_dir_all(&root).map_err(|err| CoreError::Storage(err.to_string()))?;
    fs::write(&settings_path, "[ui]\nwaveform = false\n")
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    let h = start_signed_in_core_with(&root, Some(settings_path.clone()))?;
    assert!(!h.core.snapshot().ui.waveform);

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
            && snap.now_playing.lyrics.is_some()
    }));
    assert_eq!(h.server.waveform_fetches.load(Ordering::SeqCst), 0);
    assert!(h.core.snapshot().now_playing.waveform.is_none());

    let _ = h.core.dispatch(Command::SetWaveform { enabled: true });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.ui.waveform
            && snap
                .now_playing
                .waveform
                .as_ref()
                .is_some_and(|w| w.peaks == vec![10, 20, 30, 40])
    }));
    assert_eq!(h.server.waveform_fetches.load(Ordering::SeqCst), 1);

    let _ = h.core.dispatch(Command::SetWaveform { enabled: false });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        !snap.ui.waveform && snap.now_playing.waveform.is_none()
    }));
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 1,
    });
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(102))
    }));
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
            && snap.now_playing.lyrics.is_some()
    }));
    assert_eq!(h.server.waveform_fetches.load(Ordering::SeqCst), 1);
    assert!(h.core.snapshot().now_playing.waveform.is_none());
    let body =
        fs::read_to_string(&settings_path).map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("waveform = false"), "{body}");

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn waveform_is_not_requested_when_the_server_lacks_analysis() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-nowave-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    server.analysis.store(false, Ordering::SeqCst);
    let h = start_signed_in_core_on(&root, server, None)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        let snap = h.core.snapshot();
        snap.now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == Id::from(101))
            && snap.now_playing.lyrics.is_some()
    }));
    assert_eq!(h.server.waveform_fetches.load(Ordering::SeqCst), 0);
    assert!(h.core.snapshot().now_playing.waveform.is_none());

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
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
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
            && h.audio.prefetched_tracks() == vec![Id::from(102)]
            && h.core.snapshot().now_playing.lyrics.is_some()
            && h.core
                .snapshot()
                .now_playing
                .waveform
                .as_ref()
                .is_some_and(|w| w.peaks == vec![10, 20, 30, 40])
    }));
    let gains = h.audio.source_gains();
    assert!(
        matches!(gains.first(), Some((id, gain)) if *id == Id::from(101) && (gain - 1.25).abs() < 1e-3)
    );
    assert!(
        matches!(gains.get(1), Some((id, gain)) if *id == Id::from(102) && (gain - 1.0).abs() < 1e-3)
    );

    let stops_before = h.audio.stop_count();
    let _ = h.core.dispatch(Command::TransferTo {
        device_id: Id::from(999),
    });
    assert!(wait_until(|| {
        !h.core.snapshot().playback.is_active_player && h.audio.stop_count() > stops_before
    }));

    let _ = h.core.dispatch(Command::SignOut);
    assert!(wait_until(|| {
        matches!(h.core.snapshot().auth, AuthState::SignedOut)
    }));
    assert!(h.server.signed_out.load(Ordering::SeqCst));
    assert_eq!(h.secrets.get(&secret_key)?, None);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn selecting_an_unknown_profile_reports_an_error_and_signs_out() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-profile-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();

    let request = h.core.dispatch(Command::SelectProfile {
        profile_id: ProfileId::new("missing")?,
    });

    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error {
                request_id: Some(id),
                error: CoreError::NotFound(_)
            } if *id == request
        ))
        .is_some()
    );
    assert!(wait_until(|| {
        matches!(h.core.snapshot().auth, AuthState::SignedOut)
    }));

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
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.server.fail_history.store(true, Ordering::SeqCst);
    h.listen_for(25);
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(wait_until(|| {
        h.audio.adopted_tracks() == vec![Id::from(102)]
            && h.core.snapshot().pending_history_count == 1
    }));

    h.server.fail_history.store(false, Ordering::SeqCst);
    h.listen_for(25);
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(102),
    });
    assert!(wait_until(|| {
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
fn artist_images_cache_revalidate_and_reload() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-artist-image-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let tiny = claveso_core::testing::TINY_PNG;
    server.set_artist_image(Id::from(10), "image/png", tiny, "\"v1\"");
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();

    let request = h.core.dispatch(Command::LoadArtistImage {
        artist_id: Id::from(10),
        size: Some(256),
    });
    let Some(Event::ArtistImageReady {
        request_id,
        artist_id,
        size,
        path,
    }) = wait_event(
        &events,
        |event| matches!(event, Event::ArtistImageReady { request_id, .. } if *request_id == request),
    )
    else {
        return Err(CoreError::Storage("artist image reply missing".to_owned()));
    };
    assert_eq!(request_id, request);
    assert_eq!(artist_id, Id::from(10));
    assert_eq!(size, Some(256));
    assert!(path.is_file());
    assert!(
        path.file_name()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|name| name == "artist_10_256.png")
    );
    assert_eq!(server.artist_image_fetches.load(Ordering::SeqCst), 1);

    let fresh = h.core.dispatch(Command::LoadArtistImage {
        artist_id: Id::from(10),
        size: Some(256),
    });
    assert!(matches!(
        wait_event(&events, |event| matches!(
            event,
            Event::ArtistImageReady { request_id: id, path: cached, .. }
                if *id == fresh && *cached == path
        )),
        Some(Event::ArtistImageReady { .. })
    ));
    assert_eq!(server.artist_image_fetches.load(Ordering::SeqCst), 1);

    h.clock.advance(8 * 24 * 60 * 60 * 1_000);
    let revalidated = h.core.dispatch(Command::LoadArtistImage {
        artist_id: Id::from(10),
        size: Some(256),
    });
    assert!(
        matches!(
            wait_event(&events, |event| matches!(
                event,
                Event::ArtistImageReady { request_id: id, path: cached, .. }
                    if *id == revalidated && *cached == path
            )),
            Some(Event::ArtistImageReady { .. })
        ),
        "a matching ETag must keep the cached file"
    );
    assert_eq!(server.artist_image_fetches.load(Ordering::SeqCst), 1);

    h.clock.advance(8 * 24 * 60 * 60 * 1_000);
    server.set_artist_image(Id::from(10), "image/jpeg", tiny, "\"v2\"");
    let changed = h.core.dispatch(Command::LoadArtistImage {
        artist_id: Id::from(10),
        size: Some(256),
    });
    let Some(Event::ArtistImageReady { path: new_path, .. }) = wait_event(
        &events,
        |event| matches!(event, Event::ArtistImageReady { request_id, .. } if *request_id == changed),
    ) else {
        return Err(CoreError::Storage(
            "changed artist image missing".to_owned(),
        ));
    };
    assert_ne!(new_path, path);
    assert!(new_path.is_file());
    assert!(
        !path.exists(),
        "replaced image format must remove the old file"
    );
    assert_eq!(server.artist_image_fetches.load(Ordering::SeqCst), 2);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn artist_images_report_missing_and_drop_stale_replies() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-artist-image-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let tiny = claveso_core::testing::TINY_PNG;
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();

    let missing = h.core.dispatch(Command::LoadArtistImage {
        artist_id: Id::from(11),
        size: Some(256),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: Some(id), error: CoreError::NotFound(_) }
                if *id == missing
        ))
        .is_some(),
        "an artist without an image must report NotFound"
    );

    server.set_artist_image(Id::from(12), "image/png", tiny, "\"hold\"");
    server.hold_artist_image.store(true, Ordering::SeqCst);
    let stale = h.core.dispatch(Command::LoadArtistImage {
        artist_id: Id::from(12),
        size: Some(256),
    });
    let _ = h.core.dispatch(Command::SignOut);
    server.release_artist_image.add_permits(1);
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        if let Some(event) = events.recv_timeout(Duration::from_millis(50)) {
            assert!(
                !matches!(event, Event::ArtistImageReady { request_id, .. } if request_id == stale),
                "a reply from before sign-out must be dropped"
            );
        }
    }
    server.hold_artist_image.store(false, Ordering::SeqCst);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn auto_quality_negotiates_direct_playback_for_compatible_sources() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-auto-direct-{}", Uuid::new_v4()));
    let mut base = fixtures();
    base.album_details[0].tracks[0].format = "mp3".to_owned();
    base.album_details[0].tracks[0].bitrate_kbps = Some(128);
    let server = FakeServer::new(base);
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Auto,
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == AudioQuality::Auto
    }));

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| h.audio.loaded_tracks() == vec![Id::from(101)]));
    assert!(
        server
            .play_stream_results
            .lock()
            .is_ok_and(|results| results.contains(&(Id::from(101), None, 0))),
        "compatible source under the cap must stream directly"
    );
    let calls = server
        .play_stream_calls
        .lock()
        .map_err(|_| CoreError::Storage("play_stream_calls poisoned".to_owned()))?;
    let (_, options) = calls
        .iter()
        .find(|(track_id, _)| *track_id == Id::from(101))
        .ok_or_else(|| CoreError::Storage("play_stream call missing".to_owned()))?;
    assert_eq!(options.max_bitrate_kbps, Some(128));
    assert_eq!(options.start_ms, Some(0));
    assert!(options.accept.contains(&"mp3".to_owned()));
    drop(calls);
    h.listen_for(25);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 30_000,
    });
    assert!(wait_until(|| {
        h.audio.seeks().contains(&(Id::from(101), 30_000))
    }));
    assert!(
        !server.play_stream_calls.lock().is_ok_and(|calls| calls
            .iter()
            .any(|(_, options)| options.start_ms == Some(30_000))),
        "seeking a direct negotiated stream must stay local instead of forcing a transcode"
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn auto_quality_caps_profiles_renegotiates_seeks_and_reports_errors() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-auto-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    server.set_transcode_profiles(vec![
        TranscodeProfile {
            id: "aac-256".to_owned(),
            codec: "aac".to_owned(),
            container: "adts".to_owned(),
            bitrate_kbps: 256,
        },
        TranscodeProfile {
            id: "opus-256".to_owned(),
            codec: "opus".to_owned(),
            container: "ogg".to_owned(),
            bitrate_kbps: 256,
        },
    ]);
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    server.set_transcode_profiles(vec![
        TranscodeProfile {
            id: "aac-256".to_owned(),
            codec: "aac".to_owned(),
            container: "adts".to_owned(),
            bitrate_kbps: 256,
        },
        TranscodeProfile {
            id: "opus-320".to_owned(),
            codec: "opus".to_owned(),
            container: "ogg".to_owned(),
            bitrate_kbps: 320,
        },
        TranscodeProfile {
            id: "opus-256".to_owned(),
            codec: "opus".to_owned(),
            container: "ogg".to_owned(),
            bitrate_kbps: 256,
        },
    ]);
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Auto,
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == AudioQuality::Auto
    }));
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| h.audio.loaded_tracks() == vec![Id::from(101)]));
    let results = server
        .play_stream_results
        .lock()
        .map_err(|_| CoreError::Storage("play_stream_results poisoned".to_owned()))?;
    assert!(
        results.contains(&(Id::from(101), Some("opus-256".to_owned()), 0)),
        "the cap must exclude 320 kbps and accept order must prefer ogg at equal bitrate: {results:?}"
    );
    drop(results);

    h.listen_for(25);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 45_000,
    });
    assert!(wait_until(|| {
        server.play_stream_results.lock().is_ok_and(|results| {
            results.contains(&(Id::from(101), Some("opus-256".to_owned()), 45_000))
        })
    }));
    assert!(
        server
            .play_stream_calls
            .lock()
            .is_ok_and(|calls| calls.iter().any(|(track_id, options)| {
                *track_id == Id::from(101)
                    && options.start_ms == Some(45_000)
                    && options.max_bitrate_kbps == Some(256)
                    && options.accept.contains(&"ogg".to_owned())
                    && options.accept.contains(&"adts".to_owned())
            }))
    );

    server.set_transcode_profiles(vec![TranscodeProfile {
        id: "opus-128".to_owned(),
        codec: "opus".to_owned(),
        container: "ogg".to_owned(),
        bitrate_kbps: 128,
    }]);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 60_000,
    });
    assert!(wait_until(|| {
        server.play_stream_results.lock().is_ok_and(|results| {
            results.contains(&(Id::from(101), Some("opus-128".to_owned()), 60_000))
        })
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn auto_prefetched_transcode_keeps_transcode_seek_behavior() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-auto-prefetch-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Auto,
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == AudioQuality::Auto
    }));
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(
        wait_until(|| {
            h.audio.loaded_tracks() == vec![Id::from(101)]
                && h.audio.prefetched_tracks() == vec![Id::from(102)]
        }),
        "the album must load track 101 and prefetch track 102"
    );
    assert!(
        h.server
            .play_stream_results
            .lock()
            .is_ok_and(|results| results.iter().any(|(id, profile, start_ms)| {
                *id == Id::from(102) && profile.as_deref() == Some("opus-128") && *start_ms == 0
            })),
        "the prefetched FLAC must be negotiated into a transcode"
    );

    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(
        wait_until(|| h.audio.adopted_tracks() == vec![Id::from(102)]),
        "track 102 must be adopted from the prefetch"
    );
    h.listen_for(25);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 30_000,
    });
    assert!(
        wait_until(|| {
            h.server.play_stream_results.lock().is_ok_and(|results| {
                results.contains(&(Id::from(102), Some("opus-128".to_owned()), 30_000))
            })
        }),
        "seeking an adopted transcode must reopen it with start_ms"
    );
    assert!(
        !h.audio
            .seeks()
            .iter()
            .any(|(track_id, _)| *track_id == Id::from(102)),
        "a prefetched transcode must not seek locally"
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn auto_quality_refreshes_profiles_and_reports_final_errors() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-auto-err-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Auto,
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == AudioQuality::Auto
    }));
    server.set_transcode_profiles(vec![TranscodeProfile {
        id: "opus-512".to_owned(),
        codec: "opus".to_owned(),
        container: "ogg".to_owned(),
        bitrate_kbps: 512,
    }]);
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(
        wait_until(|| {
            server.play_stream_results.lock().is_ok_and(|results| {
                results.contains(&(Id::from(101), Some("opus-512".to_owned()), 0))
            })
        }),
        "a 406 after live profile changes must refresh info and retry with the new cap"
    );
    assert!(
        matches!(
            &h.core.snapshot().auth,
            AuthState::SignedIn { server_info, .. }
                if server_info.transcode_profiles.iter().any(|profile| profile.id == "opus-512")
        ),
        "the refreshed profiles must reach the snapshot"
    );

    server.fail_play_stream(Some(CoreError::NoCompatibleFormat));
    h.listen_for(25);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 10_000,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error {
                request_id: None,
                error: CoreError::NoCompatibleFormat
            }
        ))
        .is_some(),
        "406 must surface when refreshing does not change the cap"
    );
    server.fail_play_stream(Some(CoreError::Validation(
        "invalid playback options".to_owned(),
    )));
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error {
                request_id: None,
                error: CoreError::Validation(_)
            }
        ))
        .is_some(),
        "a 422 negotiation validation error must surface"
    );
    server.fail_play_stream(None);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn auto_quality_is_rejected_when_the_server_disables_transcoding() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-auto-off-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    server.transcoding.store(false, Ordering::SeqCst);
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();
    let request = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Auto,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: Some(id), error: CoreError::AutoUnavailable }
                if *id == request
        ))
        .is_some()
    );
    assert_eq!(
        h.core.snapshot().playback.audio_quality,
        AudioQuality::Original
    );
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
    let clock = Arc::clone(&h.clock);
    h.core.shutdown();

    let media = Arc::new(FakeMediaControls::default());
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .device_name("MacBook (TUI)")
        .build()?;
    let adapters = PlatformAdapters::builder(secrets as Arc<dyn SecretStore>)
        .media_controls(Arc::clone(&media) as Arc<dyn MediaControls>)
        .clock(move || clock.now_ms())
        .gateway_factory(server.factory())
        .build();

    let restored = Core::start(config, adapters)?;
    assert!(wait_until(|| {
        matches!(
            restored.snapshot().auth,
            AuthState::SignedIn {
                device_id: Some(id),
                ..
            } if id == Id::from(77)
        ) && restored.snapshot().connect.status == ConnectStatus::Connected
    }));

    media.emit(MediaCommand::Next);
    assert!(wait_until(|| {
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
    assert!(wait_until(|| {
        matches!(
            h.core.snapshot().playback.audio_quality,
            AudioQuality::Transcode { .. }
        )
    }));

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.listen_for(25);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 45_000,
    });
    assert!(wait_until(|| {
        h.server.transcode_calls.lock().is_ok_and(|g| {
            g.iter()
                .any(|(id, prof, ms)| *id == Id::from(101) && prof == "opus-128" && *ms == 45_000)
        })
    }));
    assert_eq!(h.core.snapshot().pending_history_count, 0);
    assert!(
        h.server.recorded_history.lock().is_ok_and(|g| g.is_empty()),
        "transcode seek must not emit a fake Skip history entry"
    );

    h.finish_current_step();
    let seek_target = h
        .core
        .snapshot()
        .playback
        .local_position
        .ok_or_else(|| CoreError::Storage("missing seek anchor".to_owned()))?
        .position_ms;
    let updates = h.media.update_count();
    h.audio.emit(AudioEvent::Position {
        track_id: Id::from(101),
        position_ms: seek_target + 1_000,
    });
    assert!(wait_until(|| h.media.update_count() > updates));
    assert!(
        !sent(&h)
            .iter()
            .any(|c| matches!(c, SessionCommand::PlayerReport { .. })),
        "small drift below threshold must not send PlayerReport"
    );

    h.audio.emit(AudioEvent::Position {
        track_id: Id::from(101),
        position_ms: seek_target + 10_000,
    });
    assert!(wait_until(|| {
        h.server.received(&SessionCommand::PlayerReport {
            index: 0,
            position_ms: seek_target + 10_000,
            buffering: false,
        })
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn flush_history_ignores_backoff_and_drops_only_the_rejected_entry() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-flush-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.server.fail_history.store(true, Ordering::SeqCst);
    h.listen_for(25);
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(wait_until(|| {
        h.core.snapshot().pending_history_count == 1
    }));

    assert!(wait_until(|| {
        h.audio.adopted_tracks() == vec![Id::from(102)]
    }));
    h.listen_for(25);
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(102),
    });
    assert!(wait_until(|| {
        h.core.snapshot().pending_history_count == 2
    }));

    if let Ok(mut tracks) = h.server.rejected_history_tracks.lock() {
        tracks.push(Id::from(101));
    }
    h.server.fail_history.store(false, Ordering::SeqCst);
    let _ = h.core.dispatch(Command::FlushHistory);
    assert!(wait_until(|| {
        h.core.snapshot().pending_history_count == 0
    }));
    let recorded: Vec<_> = h
        .server
        .recorded_history
        .lock()
        .map_or_default(|g| g.iter().map(|e| e.track_id).collect());
    assert_eq!(recorded, [Id::from(102)]);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn manual_flush_during_a_running_flush_still_runs() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-flush-race-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let recorded = || h.server.recorded_history.lock().map_or(0, |g| g.len());

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.server.hold_history.store(true, Ordering::SeqCst);
    h.listen_for(25);
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(wait_until(|| {
        h.audio.adopted_tracks() == vec![Id::from(102)]
    }));
    h.listen_for(25);
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(102),
    });
    assert!(wait_until(|| {
        h.core.snapshot().pending_history_count == 2
    }));

    let _ = h.core.dispatch(Command::FlushHistory);
    let marker = AudioQuality::Transcode {
        profile: "opus-128".to_owned(),
    };
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: marker.clone(),
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == marker
    }));
    h.server.release_history.add_permits(2);
    assert!(wait_until(|| recorded() == 2));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

fn wait_event(
    events: &claveso_core::EventSubscription,
    mut pred: impl FnMut(&Event) -> bool,
) -> Option<Event> {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if let Some(event) = events.recv_timeout(Duration::from_millis(50))
            && pred(&event)
        {
            return Some(event);
        }
    }
    None
}

#[test]
fn snapshot_churn_never_drops_request_results_for_slow_subscribers() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-churn-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();

    for _ in 0..2 {
        let last = AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        };
        for _ in 0..199 {
            let _ = h.core.dispatch(Command::SetAudioQuality {
                quality: AudioQuality::Original,
            });
        }
        let _ = h.core.dispatch(Command::SetAudioQuality {
            quality: last.clone(),
        });
        assert!(wait_until(|| {
            h.core.snapshot().playback.audio_quality == last
        }));
    }

    let request = h.core.dispatch(Command::LoadAlbum { id: Id::from(55) });
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Original,
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == AudioQuality::Original
    }));
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::AlbumLoaded { request_id, .. } if *request_id == request
        ))
        .is_some()
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn stalled_catalog_query_never_blocks_playback_or_drops_track_end() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-stall-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.server.hold_album.store(true, Ordering::SeqCst);
    let stalled = h.core.dispatch(Command::LoadAlbum { id: Id::from(55) });
    for step in 0..200 {
        h.audio.emit(AudioEvent::Position {
            track_id: Id::from(101),
            position_ms: step * 200,
        });
    }
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    let _ = h.core.dispatch(Command::Pause);
    assert!(wait_until(|| {
        h.server.received(&SessionCommand::TrackEnded { index: 0 })
            && h.server.received(&SessionCommand::Pause)
    }));

    h.server.release_album.add_permits(1);
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::AlbumLoaded { request_id, .. } if *request_id == stalled
        ))
        .is_some()
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn replay_gain_change_updates_playing_and_prefetched_tracks() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-rg-change-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
            && h.audio.prefetched_tracks() == vec![Id::from(102)]
    }));

    let _ = h.core.dispatch(Command::SetReplayGain {
        mode: ReplayGainMode::Off,
        preamp_db: 0.0,
    });
    assert!(wait_until(|| {
        h.audio.gain_updates() == vec![(Id::from(101), 1.0), (Id::from(102), 1.0)]
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn gapless_next_track_is_adopted_without_opening_a_new_stream() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-adopt-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
            && h.audio.prefetched_tracks() == vec![Id::from(102)]
    }));

    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(101),
    });
    assert!(wait_until(|| {
        h.audio.adopted_tracks() == vec![Id::from(102)]
            && h.audio.gain_updates() == vec![(Id::from(102), 1.0)]
    }));
    h.audio.emit(AudioEvent::TrackEnded {
        track_id: Id::from(102),
    });
    assert!(wait_until(|| {
        h.server.received(&SessionCommand::TrackEnded { index: 1 })
    }));
    assert_eq!(h.audio.loaded_tracks(), vec![Id::from(101)]);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn pausing_keeps_the_position_and_resuming_reanchors_it() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-pause-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 90_000,
    });
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .playback
            .local_position
            .is_some_and(|position| position.position_ms == 90_000)
    }));
    let anchored = h
        .core
        .snapshot()
        .playback
        .local_position
        .ok_or_else(|| CoreError::Storage("missing seek anchor".to_owned()))?;

    let anchored_at = |ms: i64| {
        h.core
            .snapshot()
            .playback
            .local_position
            .is_some_and(|position| position.position_ms == 90_000 && position.anchored_at_ms == ms)
    };

    h.clock.advance(20);
    let _ = h.core.dispatch(Command::Pause);
    assert!(
        wait_until(|| anchored_at(anchored.anchored_at_ms + 20)),
        "paused at {:?}",
        h.core.snapshot().playback.local_position
    );

    h.clock.advance(20);
    assert_eq!(
        h.core.snapshot().playback_position_ms(h.clock.now_ms()),
        Some(90_000)
    );
    let _ = h.core.dispatch(Command::Resume);
    assert!(
        wait_until(|| anchored_at(anchored.anchored_at_ms + 40)),
        "resumed at {:?}",
        h.core.snapshot().playback.local_position
    );
    h.clock.advance(500);
    assert_eq!(
        h.core.snapshot().playback_position_ms(h.clock.now_ms()),
        Some(90_500)
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn reload_request_reloads_the_playing_track_and_ignores_others() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-reload-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));

    h.audio.emit(AudioEvent::ReloadRequired {
        track_id: Id::from(999),
        position_ms: 1_000,
    });
    h.audio.emit(AudioEvent::ReloadRequired {
        track_id: Id::from(101),
        position_ms: 30_000,
    });
    assert!(
        wait_until(|| {
            h.audio.loaded_tracks() == vec![Id::from(101), Id::from(101)]
                && h.audio.seeks().last() == Some(&(Id::from(101), 30_000))
                && h.audio.seeks().iter().all(|(id, _)| *id == Id::from(101))
                && h.core
                    .snapshot()
                    .playback
                    .local_position
                    .is_some_and(|p| p.position_ms == 30_000)
        }),
        "loaded={:?} seeks={:?} position={:?}",
        h.audio.loaded_tracks(),
        h.audio.seeks(),
        h.core.snapshot().playback.local_position
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn loading_a_new_track_during_a_stall_clears_buffering() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-stall-skip-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));
    h.audio.emit(AudioEvent::Buffering {
        track_id: Id::from(101),
        buffering: true,
    });
    assert!(wait_until(|| { h.core.snapshot().playback.buffering }));

    let _ = h.core.dispatch(Command::PlayQueue {
        tracks: vec![Id::from(102)],
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101), Id::from(102)]
    }));
    assert!(wait_until(|| { !h.core.snapshot().playback.buffering }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn slow_play_album_never_overrides_a_newer_play() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-play-race-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    h.server.hold_album.store(true, Ordering::SeqCst);
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    let _ = h.core.dispatch(Command::PlayQueue {
        tracks: vec![Id::from(102)],
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(102)]
    }));
    h.server.release_album.add_permits(1);
    h.apply_pending_replies();

    let plays: Vec<SessionCommand> = sent(&h)
        .into_iter()
        .filter(|c| matches!(c, SessionCommand::PlayQueue { .. }))
        .collect();
    assert_eq!(
        plays,
        vec![SessionCommand::PlayQueue {
            tracks: vec![Id::from(102)],
            start_index: 0,
        }]
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn track_lists_genres_and_favorites_are_loaded() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-browse-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();
    let _ = h.core.dispatch(Command::LoadTracks {
        query: tracks_query(&LibraryFilter::default(), None),
    });
    let _ = h.core.dispatch(Command::LoadGenres);
    let _ = h.core.dispatch(Command::LoadFavorites {
        query: page_query(None),
    });

    let deadline = Instant::now() + PATIENCE;
    let mut tracks_seen = false;
    let mut genres_seen = false;
    let mut favorites_seen = false;
    while Instant::now() < deadline && !(tracks_seen && genres_seen && favorites_seen) {
        match events.recv_timeout(Duration::from_millis(50)) {
            Some(Event::TracksLoaded { page, .. }) => {
                assert_eq!(page.items.len(), 2);
                tracks_seen = true;
            }
            Some(Event::GenresLoaded { genres, .. }) => {
                assert_eq!(genres.len(), 0);
                genres_seen = true;
            }
            Some(Event::FavoritesLoaded { page, .. }) => {
                assert!(matches!(page.items.first(), Some(Favorite::Track { .. })));
                favorites_seen = true;
            }
            Some(_) | None => {}
        }
    }
    assert!(tracks_seen && genres_seen && favorites_seen);
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn sign_in_loads_the_listen_rule_into_the_snapshot() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-rule-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let rule = h.core.snapshot().listen_rule.clone();
    assert_eq!(
        rule.map(|user| (user.rule.percent, user.custom)),
        Some((50, false))
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorite_toggle_reaches_the_server_and_emits_an_event() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-favorite-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();
    let _ = h.core.dispatch(Command::SetFavorite {
        kind: FavoriteKind::Track,
        id: Id::from(101),
        favorite: true,
    });
    let deadline = Instant::now() + PATIENCE;
    let mut changed = None;
    while Instant::now() < deadline && changed.is_none() {
        if let Some(Event::FavoriteChanged {
            kind, id, favorite, ..
        }) = events.recv_timeout(Duration::from_millis(50))
        {
            changed = Some((kind, id, favorite));
        }
    }
    assert_eq!(changed, Some((FavoriteKind::Track, Id::from(101), true)));
    assert_eq!(
        h.server
            .favorite_writes
            .lock()
            .map_or_default(|writes| writes.clone()),
        vec![(FavoriteKind::Track, Id::from(101), true)]
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn queue_metadata_is_fetched_in_one_batch() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-batch-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let _ = h.core.dispatch(Command::PlayQueue {
        tracks: vec![Id::from(101), Id::from(102)],
        start_index: 0,
    });
    assert!(wait_until(|| {
        let snapshot = h.core.snapshot();
        snapshot.queue_tracks.contains_key(&Id::from(101))
            && snapshot.queue_tracks.contains_key(&Id::from(102))
    }));
    assert_eq!(
        h.server.track_fetches.load(Ordering::SeqCst),
        0,
        "queue metadata must not use single-track lookups"
    );
    let batches = h.server.track_batch_fetches.load(Ordering::SeqCst);
    assert!(
        batches >= 1,
        "queue metadata must come from the batch endpoint"
    );
    let _ = h.core.dispatch(Command::SetVolume { volume: 50 });
    assert!(wait_until(|| h.core.snapshot().connect.session.volume == 50));
    let _ = h.core.dispatch(Command::SetVolume { volume: 60 });
    assert!(wait_until(|| h.core.snapshot().connect.session.volume == 60));
    assert_eq!(
        h.server.track_batch_fetches.load(Ordering::SeqCst),
        batches,
        "unchanged queue must not be fetched again on Connect updates"
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn queue_metadata_retries_after_a_failed_batch() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-retry-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    h.server.fail_track_batch.store(true, Ordering::SeqCst);
    let _ = h.core.dispatch(Command::PlayQueue {
        tracks: vec![Id::from(101), Id::from(102)],
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.server.track_batch_fetches.load(Ordering::SeqCst) >= 2
            && !h.core.snapshot().queue_tracks.contains_key(&Id::from(101))
    }));
    std::thread::sleep(Duration::from_millis(50));
    h.server.fail_track_batch.store(false, Ordering::SeqCst);
    assert!(
        wait_until(|| {
            let snapshot = h.core.snapshot();
            snapshot.queue_tracks.contains_key(&Id::from(101))
                && snapshot.queue_tracks.contains_key(&Id::from(102))
        }),
        "failed queue metadata fetch must be retried"
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn query_results_from_a_previous_sign_in_are_dropped() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-stale-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();

    h.server.hold_album.store(true, Ordering::SeqCst);
    let stale = h.core.dispatch(Command::LoadAlbum { id: Id::from(55) });
    let _ = h.core.dispatch(Command::SignOut);
    assert!(wait_until(|| {
        matches!(h.core.snapshot().auth, AuthState::SignedOut)
    }));
    h.server.release_album.add_permits(1);

    h.apply_pending_replies();
    while let Some(event) = events.try_recv() {
        assert!(
            !matches!(event, Event::AlbumLoaded { request_id, .. } if request_id == stale),
            "stale album reply reached the frontend"
        );
    }

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

fn sent(h: &TestHarness) -> Vec<SessionCommand> {
    h.server
        .connect_commands
        .lock()
        .map_or_else(|_| Vec::new(), |g| g.clone())
}

#[test]
fn relative_commands_compound_back_to_back() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-relative-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    for _ in 0..3 {
        let _ = h.core.dispatch(Command::AdjustVolume { delta: 5 });
    }
    let _ = h.core.dispatch(Command::AdjustVolume { delta: 30 });
    let _ = h.core.dispatch(Command::ToggleShuffle);
    let _ = h.core.dispatch(Command::ToggleShuffle);
    for _ in 0..3 {
        let _ = h.core.dispatch(Command::CycleRepeat);
    }
    assert!(wait_until(|| {
        h.server.received(&SessionCommand::SetRepeat {
            repeat: Repeat::Off,
        })
    }));
    let volumes: Vec<u8> = sent(&h)
        .into_iter()
        .filter_map(|c| match c {
            SessionCommand::SetVolume { volume } => Some(volume),
            _ => None,
        })
        .collect();
    assert_eq!(volumes, vec![85, 90, 95, 100]);
    let toggles: Vec<SessionCommand> = sent(&h)
        .into_iter()
        .filter(|c| {
            matches!(
                c,
                SessionCommand::SetShuffle { .. } | SessionCommand::SetRepeat { .. }
            )
        })
        .collect();
    assert_eq!(
        toggles,
        vec![
            SessionCommand::SetShuffle { enabled: true },
            SessionCommand::SetShuffle { enabled: false },
            SessionCommand::SetRepeat {
                repeat: Repeat::All
            },
            SessionCommand::SetRepeat {
                repeat: Repeat::One
            },
            SessionCommand::SetRepeat {
                repeat: Repeat::Off
            },
        ]
    );

    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| {
        h.audio.loaded_tracks() == vec![Id::from(101)]
    }));
    let _ = h.core.dispatch(Command::SeekBy { delta_ms: 10_000 });
    let _ = h.core.dispatch(Command::SeekBy { delta_ms: 10_000 });
    assert!(wait_until(|| {
        sent(&h)
            .iter()
            .filter(|c| matches!(c, SessionCommand::Seek { .. }))
            .count()
            == 2
    }));
    let last_seek = sent(&h).into_iter().rev().find_map(|c| match c {
        SessionCommand::Seek { position_ms } => Some(position_ms),
        _ => None,
    });
    assert_eq!(last_seek, Some(20_000));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

fn playlist_fixtures() -> Fixtures {
    let base = fixtures();
    let tracks = base.album_details[0].tracks.clone();
    let mut favorites = playlist(300, "Favorites", &tracks);
    favorites.entries.insert(
        1,
        claveso_core::protocol::PlaylistEntry {
            position: 1,
            track_id: Id::from(999),
            track: None,
        },
    );
    for (position, entry) in favorites.entries.iter_mut().enumerate() {
        entry.position = position;
    }
    Fixtures {
        playlists: vec![favorites],
        ..base
    }
}

type PlaylistHarness = (
    claveso_core::CoreHandle,
    claveso_core::EventSubscription,
    Arc<FakeServer>,
    std::path::PathBuf,
);

fn signed_in_playlist_core() -> Result<PlaylistHarness, CoreError> {
    signed_in_playlist_core_on(FakeServer::new(playlist_fixtures()))
}

fn signed_in_playlist_core_on(server: Arc<FakeServer>) -> Result<PlaylistHarness, CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-playlist-{}", Uuid::new_v4()));
    let config =
        CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache")).build()?;
    let adapters = PlatformAdapters::builder(Arc::new(InMemorySecretStore::default()))
        .audio(Arc::new(FakeAudioBackend::default()))
        .gateway_factory(server.factory())
        .build();
    let core = Core::start(config, adapters)?;
    let events = core.subscribe();
    let _ = core.dispatch(Command::SignIn {
        profile_id: ProfileId::new("home")?,
        label: "Home".to_owned(),
        base_url: "https://music.example.com".to_owned(),
        username: "alice".to_owned(),
        password: SecretString::new("password123"),
        device_name: None,
    });
    assert!(wait_until(|| {
        core.snapshot().connect.status == ConnectStatus::Connected
    }));
    Ok((core, events, server, root))
}

#[test]
fn synced_playlist_is_read_only_and_reloads_library_changes() -> Result<(), CoreError> {
    let base = playlist_fixtures();
    let tracks = base.album_details[0].tracks.clone();
    let mut synced = playlist(301, "Road Trip", &tracks);
    synced.playlist.library_id = Some(Id::from(1));
    synced.playlist.source_path = Some("road.m3u".to_owned());
    let server = FakeServer::new(Fixtures {
        playlists: vec![synced.clone()],
        ..base
    });
    let (core, events, server, root) = signed_in_playlist_core_on(server)?;
    let id = Id::from(301);

    let load = core.dispatch(Command::LoadPlaylist { id });
    let loaded = wait_event(
        &events,
        |e| matches!(e, Event::PlaylistLoaded { request_id, .. } if *request_id == load),
    );
    assert!(
        matches!(loaded, Some(Event::PlaylistLoaded { detail, .. }) if detail.playlist.is_read_only())
    );

    for command in [
        Command::RenamePlaylist {
            id,
            name: "Renamed".to_owned(),
        },
        Command::DeletePlaylist { id },
        Command::AddToPlaylist {
            id,
            tracks: vec![Id::from(101)],
        },
    ] {
        let request = core.dispatch(command);
        assert!(
            wait_event(&events, |e| matches!(
                e,
                Event::Error { request_id: Some(r), error: CoreError::PlaylistReadOnly }
                    if *r == request
            ))
            .is_some()
        );
    }

    synced.playlist.name = "Road Trip 2".to_owned();
    server.replace_playlist(synced);
    let reload = core.dispatch(Command::LoadPlaylist { id });
    let reloaded = wait_event(
        &events,
        |e| matches!(e, Event::PlaylistLoaded { request_id, .. } if *request_id == reload),
    );
    assert!(
        matches!(reloaded, Some(Event::PlaylistLoaded { detail, .. }) if detail.playlist.name == "Road Trip 2")
    );

    server.remove_playlist(id);
    let gone = core.dispatch(Command::LoadPlaylist { id });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(r), error: CoreError::NotFound(_) } if *r == gone
        ))
        .is_some()
    );

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn playlist_import_and_export_handle_bounds_and_errors() -> Result<(), CoreError> {
    let (core, events, server, root) = signed_in_playlist_core()?;
    let content = "#EXTM3U\n#EXTINF:1,Artist - Title\nsong.flac\n";
    let request = core.dispatch(Command::ImportPlaylist {
        name: Some("Imported Mix".to_owned()),
        content: content.to_owned(),
    });
    let updated = wait_event(
        &events,
        |event| matches!(event, Event::PlaylistUpdated { request_id, .. } if *request_id == request),
    );
    assert!(matches!(
        updated,
        Some(Event::PlaylistUpdated { detail, .. }) if detail.playlist.name == "Imported Mix"
    ));
    assert!(server.playlist_imports.lock().is_ok_and(|imports| {
        imports
            .iter()
            .any(|(name, body)| name.as_deref() == Some("Imported Mix") && body == content)
    }));

    let too_large = "x".repeat(claveso_core::protocol::limits::MAX_M3U_BYTES + 1);
    let imports_before = server
        .playlist_imports
        .lock()
        .map_or_else(|_| usize::MAX, |imports| imports.len());
    let oversized = core.dispatch(Command::ImportPlaylist {
        name: None,
        content: too_large,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: Some(id), error: CoreError::Validation(_) }
                if *id == oversized
        ))
        .is_some(),
        "content over the 2 MiB limit must be rejected before reaching the gateway"
    );
    assert_eq!(
        server
            .playlist_imports
            .lock()
            .map_or_else(|_| usize::MAX, |imports| imports.len()),
        imports_before
    );

    for error in [
        CoreError::Validation("invalid M3U".to_owned()),
        CoreError::Server("HTTP 503: smart playlist timeout".to_owned()),
    ] {
        server.fail_playlist_import(Some(error.clone()));
        let request = core.dispatch(Command::ImportPlaylist {
            name: None,
            content: content.to_owned(),
        });
        assert!(
            wait_event(&events, |event| matches!(
                event,
                Event::Error { request_id: Some(id), error: returned }
                    if *id == request && *returned == error
            ))
            .is_some(),
            "import errors must reach the requesting UI"
        );
    }
    server.fail_playlist_import(None);

    let text = "#EXTM3U\n#PLAYLIST:Exported\n";
    server.set_playlist_export_text(text);
    let export = core.dispatch(Command::ExportPlaylist { id: Id::from(300) });
    let exported = wait_event(
        &events,
        |event| matches!(event, Event::PlaylistExported { request_id, .. } if *request_id == export),
    );
    assert!(matches!(
        exported,
        Some(Event::PlaylistExported { id, content, .. })
            if id == Id::from(300) && content == text
    ));
    assert!(
        server
            .playlist_exports
            .lock()
            .is_ok_and(|ids| ids.contains(&Id::from(300)))
    );

    server.fail_playlist_export(Some(CoreError::NotFound("playlist".to_owned())));
    let failed = core.dispatch(Command::ExportPlaylist { id: Id::from(999) });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: Some(id), error: CoreError::NotFound(_) }
                if *id == failed
        ))
        .is_some(),
        "export failures must reach the requesting UI"
    );
    server.fail_playlist_export(None);

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn back_to_back_playlist_edits_both_apply() -> Result<(), CoreError> {
    let (core, events, _server, root) = signed_in_playlist_core()?;
    let playlist_id = Id::from(300);

    let first = core.dispatch(Command::AddToPlaylist {
        id: playlist_id,
        tracks: vec![Id::from(101)],
    });
    let second = core.dispatch(Command::AddToPlaylist {
        id: playlist_id,
        tracks: vec![Id::from(102)],
    });

    let mut revisions = HashMap::new();
    let deadline = Instant::now() + PATIENCE;
    while revisions.len() < 2 && Instant::now() < deadline {
        match events.recv_timeout(Duration::from_millis(50)) {
            Some(Event::PlaylistUpdated { request_id, detail }) => {
                revisions.insert(request_id, detail.playlist.revision);
            }
            Some(Event::Error { request_id, error }) => {
                return Err(CoreError::Validation(format!(
                    "edit {request_id:?} failed: {error}"
                )));
            }
            _ => {}
        }
    }
    assert_eq!(revisions.get(&first), Some(&2));
    assert_eq!(revisions.get(&second), Some(&3));

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn playlist_edits_track_revisions_in_core_and_recover_from_conflicts() -> Result<(), CoreError> {
    let (core, events, server, root) = signed_in_playlist_core()?;
    let playlist_id = Id::from(300);

    let add = core.dispatch(Command::AddToPlaylist {
        id: playlist_id,
        tracks: vec![Id::from(102)],
    });
    let updated = wait_event(
        &events,
        |e| matches!(e, Event::PlaylistUpdated { request_id, .. } if *request_id == add),
    );
    assert!(matches!(
        updated,
        Some(Event::PlaylistUpdated { detail, .. }) if detail.playlist.revision == 2
    ));

    server.bump_playlist_revision(playlist_id);
    let rename = core.dispatch(Command::RenamePlaylist {
        id: playlist_id,
        name: "Stale".to_owned(),
    });
    let reloaded = wait_event(
        &events,
        |e| matches!(e, Event::PlaylistLoaded { request_id, .. } if *request_id == rename),
    );
    assert!(matches!(
        reloaded,
        Some(Event::PlaylistLoaded { detail, .. }) if detail.playlist.revision == 3
    ));
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(id), error: CoreError::Conflict } if *id == rename
        ))
        .is_some()
    );

    let retry = core.dispatch(Command::RenamePlaylist {
        id: playlist_id,
        name: "Fresh".to_owned(),
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::PlaylistUpdated { request_id, detail }
                if *request_id == retry && detail.playlist.name == "Fresh"
        ))
        .is_some()
    );

    let _ = core.dispatch(Command::PlayPlaylist {
        playlist_id,
        start_index: 2,
    });
    assert!(wait_until(|| {
        server.received(&SessionCommand::PlayQueue {
            tracks: vec![Id::from(101), Id::from(102), Id::from(102)],
            start_index: 1,
        })
    }));

    let unavailable = core.dispatch(Command::PlayPlaylist {
        playlist_id,
        start_index: 1,
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(id), error: CoreError::EntryUnavailable } if *id == unavailable
        ))
        .is_some()
    );

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

fn smart_rules(genre: &str) -> claveso_core::protocol::SmartRules {
    use claveso_core::protocol::{
        Condition, Rule, SmartLimit, SmartRules, SortBy, SortKey, TextMatch, TextOp,
    };
    SmartRules {
        matches: Rule::Any(vec![Rule::Where(Condition::Genre(TextMatch {
            op: TextOp::Is,
            value: genre.to_owned(),
        }))]),
        sort: vec![SortKey {
            by: SortBy::Plays,
            desc: true,
        }],
        limit: Some(SmartLimit::Tracks(25)),
    }
}

#[test]
fn smart_playlist_rules_are_created_edited_and_tracked() -> Result<(), CoreError> {
    let (core, events, server, root) = signed_in_playlist_core()?;

    let create = core.dispatch(Command::CreateSmartPlaylist {
        name: "Jazz".to_owned(),
        rules: smart_rules("Jazz"),
    });
    let created = wait_event(&events, |e| {
        matches!(
            e,
            Event::PlaylistUpdated { request_id, .. } if *request_id == create
        )
    });
    let Some(Event::PlaylistUpdated { detail, .. }) = created else {
        return Err(CoreError::Storage("missing smart create reply".to_owned()));
    };
    assert_eq!(detail.playlist.rules.as_ref(), Some(&smart_rules("Jazz")));
    let id = detail.playlist.id;

    let edit = core.dispatch(Command::SetPlaylistRules {
        id,
        rules: smart_rules("Rock"),
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::PlaylistUpdated { request_id, detail }
                if *request_id == edit
                    && detail.playlist.rules.as_ref() == Some(&smart_rules("Rock"))
        ))
        .is_some()
    );

    server.bump_playlist_revision(id);
    let stale = core.dispatch(Command::SetPlaylistRules {
        id,
        rules: smart_rules("Pop"),
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::PlaylistLoaded { request_id, detail }
                if *request_id == stale && detail.playlist.revision == 3
        ))
        .is_some()
    );
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(request), error: CoreError::Conflict }
                if *request == stale
        ))
        .is_some()
    );
    let retry = core.dispatch(Command::SetPlaylistRules {
        id,
        rules: smart_rules("Pop"),
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::PlaylistUpdated { request_id, detail }
                if *request_id == retry
                    && detail.playlist.rules.as_ref() == Some(&smart_rules("Pop"))
        ))
        .is_some()
    );

    let plain = core.dispatch(Command::SetPlaylistRules {
        id: Id::from(300),
        rules: smart_rules("Pop"),
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(request), error: CoreError::Validation(_) }
                if *request == plain
        ))
        .is_some(),
        "a plain playlist must not accept rules"
    );

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn positional_edits_conflict_when_the_shown_entries_are_stale() -> Result<(), CoreError> {
    let (core, events, server, root) = signed_in_playlist_core()?;
    let playlist_id = Id::from(300);

    let unseen = core.dispatch(Command::RemoveFromPlaylist {
        id: playlist_id,
        position: 0,
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(id), error: CoreError::Conflict } if *id == unseen
        ))
        .is_some(),
        "a positional edit on a playlist the frontend never loaded must not guess the revision"
    );

    server.bump_playlist_revision(playlist_id);
    let _ = core.dispatch(Command::PlayPlaylist {
        playlist_id,
        start_index: 0,
    });
    let stale_remove = core.dispatch(Command::RemoveFromPlaylist {
        id: playlist_id,
        position: 0,
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::Error { request_id: Some(id), error: CoreError::Conflict } if *id == stale_remove
        ))
        .is_some()
    );
    let fresh_remove = core.dispatch(Command::RemoveFromPlaylist {
        id: playlist_id,
        position: 0,
    });
    assert!(
        wait_event(&events, |e| matches!(
            e,
            Event::PlaylistUpdated { request_id, .. } if *request_id == fresh_remove
        ))
        .is_some()
    );

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn settings_file_roundtrips_preferences_across_restarts() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-settings-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .settings_file(&settings_path)
        .build()?;
    let core = Core::start_in_memory(
        config,
        PlatformAdapters::builder(Arc::new(InMemorySecretStore::default())).build(),
    )?;

    let _ = core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        },
    });
    let _ = core.dispatch(Command::SetReplayGain {
        mode: ReplayGainMode::Album,
        preamp_db: -1.5,
    });
    let _ = core.dispatch(Command::SetTheme {
        variant: ThemeVariant::Light,
    });
    let _ = core.dispatch(Command::SetWaveform { enabled: false });
    assert!(wait_until(|| {
        let snapshot = core.snapshot();
        snapshot.playback.audio_quality
            == AudioQuality::Transcode {
                profile: "opus-128".to_owned(),
            }
            && snapshot.playback.replay_gain_mode == ReplayGainMode::Album
            && (snapshot.playback.preamp_db + 1.5).abs() < 1e-9
            && snapshot.ui.theme == ThemeVariant::Light
            && !snapshot.ui.waveform
    }));
    core.shutdown();
    assert!(settings_path.is_file());

    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .settings_file(&settings_path)
        .build()?;
    let restarted = Core::start_in_memory(
        config,
        PlatformAdapters::builder(Arc::new(InMemorySecretStore::default())).build(),
    )?;
    let snapshot = restarted.snapshot();
    assert_eq!(
        snapshot.playback.audio_quality,
        AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        }
    );
    assert_eq!(snapshot.playback.replay_gain_mode, ReplayGainMode::Album);
    assert!((snapshot.playback.preamp_db + 1.5).abs() < 1e-9);
    assert_eq!(snapshot.ui.theme, ThemeVariant::Light);
    assert!(!snapshot.ui.waveform);

    restarted.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn chosen_locale_persists_and_system_locale_applies_otherwise() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-locale-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    let start = || -> Result<CoreHandle, CoreError> {
        let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
            .settings_file(&settings_path)
            .system_locale(Locale::PtBr)
            .build()?;
        Core::start_in_memory(
            config,
            PlatformAdapters::builder(Arc::new(InMemorySecretStore::default())).build(),
        )
    };
    let read = || fs::read_to_string(&settings_path).unwrap_or_default();

    let core = start()?;
    assert_eq!(core.snapshot().ui.locale(), Locale::PtBr);
    assert_eq!(core.snapshot().ui.locale_choice, None);

    let _ = core.dispatch(Command::SetLocale {
        locale: Some(Locale::En),
    });
    assert!(wait_until(|| { core.snapshot().ui.locale() == Locale::En }));
    assert!(read().contains("locale = \"en\""), "{}", read());
    core.shutdown();

    let restarted = start()?;
    assert_eq!(restarted.snapshot().ui.locale(), Locale::En);
    assert_eq!(restarted.snapshot().ui.locale_choice, Some(Locale::En));
    let _ = restarted.dispatch(Command::SetLocale { locale: None });
    assert!(wait_until(|| {
        restarted.snapshot().ui.locale() == Locale::PtBr
    }));
    assert!(!read().contains("locale"), "{}", read());

    restarted.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn playback_steps_from_the_settings_file_reach_the_snapshot() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-steps-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    fs::create_dir_all(&root).map_err(|err| CoreError::Storage(err.to_string()))?;
    fs::write(
        &settings_path,
        "[playback]\nseek_step_secs = 30\nvolume_step = 10\n",
    )
    .map_err(|err| CoreError::Storage(err.to_string()))?;

    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .settings_file(&settings_path)
        .build()?;
    let core = Core::start_in_memory(
        config,
        PlatformAdapters::builder(Arc::new(InMemorySecretStore::default())).build(),
    )?;
    let ui = core.snapshot().ui;
    assert_eq!(ui.seek_step_ms, 30_000);
    assert_eq!(ui.volume_step, 10);

    core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn unavailable_transcode_profile_is_reset_after_sign_in() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-quality-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    fs::create_dir_all(&root).map_err(|err| CoreError::Storage(err.to_string()))?;
    fs::write(
        &settings_path,
        "[audio]\nquality = \"transcode\"\ntranscode_profile = \"missing\"\n",
    )
    .map_err(|err| CoreError::Storage(err.to_string()))?;

    let h = start_signed_in_core_with(&root, Some(settings_path.clone()))?;
    assert!(wait_until(|| {
        h.core.snapshot().playback.audio_quality == AudioQuality::Original
    }));
    let body =
        fs::read_to_string(&settings_path).map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("quality = \"original\""), "{body}");

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn removed_transcode_profile_refreshes_server_info_and_falls_back_to_original()
-> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-profile-drop-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        },
    });
    assert!(wait_until(|| matches!(
        h.core.snapshot().playback.audio_quality,
        AudioQuality::Transcode { .. }
    )));

    h.server.set_transcode_profiles(vec![TranscodeProfile {
        id: "aac-256".to_owned(),
        codec: "aac".to_owned(),
        container: "adts".to_owned(),
        bitrate_kbps: 256,
    }]);
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(
        wait_until(|| h.audio.loaded_tracks() == vec![Id::from(101)]),
        "the fallback direct stream must start playing"
    );
    assert_eq!(
        h.core.snapshot().playback.audio_quality,
        AudioQuality::Original
    );
    assert!(
        matches!(
            &h.core.snapshot().auth,
            AuthState::SignedIn { server_info, .. }
                if server_info.transcode_profiles.len() == 1
                    && server_info.transcode_profiles[0].id == "aac-256"
        ),
        "the refreshed profile list must reach the snapshot"
    );
    assert!(h.server.transcode_calls.lock().is_ok_and(|calls| {
        calls
            .iter()
            .any(|(id, profile, _)| *id == Id::from(101) && profile == "opus-128")
    }));
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: None, error: CoreError::ProfileUnavailable { profile } }
                if profile == "opus-128"
        ))
        .is_some(),
        "the reset must emit the localized profile notice"
    );

    let request = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        },
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: Some(id), error: CoreError::InvalidConfig(_) }
                if *id == request
        ))
        .is_some(),
        "the removed profile must stay unselectable after the refresh"
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn profile_fallback_still_seeks_and_resets_when_info_refresh_fails() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-profile-seek-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;
    let events = h.core.subscribe();
    let _ = h.core.dispatch(Command::SetAudioQuality {
        quality: AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        },
    });
    assert!(wait_until(|| matches!(
        h.core.snapshot().playback.audio_quality,
        AudioQuality::Transcode { .. }
    )));
    let _ = h.core.dispatch(Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 0,
    });
    assert!(wait_until(|| h.audio.loaded_tracks() == vec![Id::from(101)]));

    h.server.set_transcode_profiles(Vec::new());
    h.server.fail_info.store(true, Ordering::SeqCst);
    h.listen_for(25);
    let _ = h.core.dispatch(Command::Seek {
        position_ms: 45_000,
    });
    assert!(
        wait_until(|| h.audio.seeks().contains(&(Id::from(101), 45_000))),
        "the direct fallback must seek to the requested position"
    );
    assert_eq!(
        h.core.snapshot().playback.audio_quality,
        AudioQuality::Original
    );
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: None, error: CoreError::ProfileUnavailable { profile } }
                if profile == "opus-128"
        ))
        .is_some(),
        "the reset must be reported even when refreshing server info fails"
    );
    assert!(h.server.transcode_calls.lock().is_ok_and(|calls| {
        calls
            .iter()
            .any(|(id, profile, ms)| *id == Id::from(101) && profile == "opus-128" && *ms == 45_000)
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn relative_preamp_and_theme_commands_compound() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-relative-{}", Uuid::new_v4()));
    let h = start_signed_in_core(&root)?;

    let _ = h.core.dispatch(Command::SetReplayGain {
        mode: ReplayGainMode::Album,
        preamp_db: 0.0,
    });
    for _ in 0..3 {
        let _ = h.core.dispatch(Command::AdjustPreamp { delta_db: 1.0 });
    }
    assert!(wait_until(|| {
        let playback = &h.core.snapshot().playback;
        (playback.preamp_db - 3.0).abs() < 1e-9
            && playback.replay_gain_mode == ReplayGainMode::Album
    }));

    let _ = h.core.dispatch(Command::AdjustPreamp { delta_db: 100.0 });
    assert!(wait_until(|| {
        (h.core.snapshot().playback.preamp_db - MAX_PREAMP_DB).abs() < 1e-9
    }));

    for _ in 0..3 {
        let _ = h.core.dispatch(Command::ToggleTheme);
    }
    assert!(wait_until(|| {
        h.core.snapshot().ui.theme == ThemeVariant::Light
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn output_device_choice_reaches_the_backend_snapshot_and_settings_file() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-device-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    let h = start_signed_in_core_with(&root, Some(settings_path.clone()))?;
    let devices = vec![
        OutputDevice {
            id: "builtin".to_owned(),
            name: "Speakers".to_owned(),
            kind: OutputKind::Speakers,
            is_default: true,
        },
        OutputDevice {
            id: "usb-1".to_owned(),
            name: "USB DAC".to_owned(),
            kind: OutputKind::Usb,
            is_default: false,
        },
    ];
    h.audio.set_output_devices(devices.clone());

    let _ = h.core.dispatch(Command::RefreshOutputDevices);
    assert!(wait_until(|| {
        *h.core.snapshot().playback.output_devices == devices
    }));

    let _ = h.core.dispatch(Command::SetOutputDevice {
        device: Some("usb-1".to_owned()),
    });
    assert!(wait_until(|| {
        h.core.snapshot().playback.output_device.as_deref() == Some("usb-1")
    }));
    assert_eq!(
        h.audio.selected_devices(),
        vec![None, Some("usb-1".to_owned())]
    );
    let body =
        fs::read_to_string(&settings_path).map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("output_device = \"usb-1\""), "{body}");

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn cache_limit_and_clear_update_the_snapshot_and_settings_file() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-cache-{}", Uuid::new_v4()));
    let settings_path = root.join("config.toml");
    let h = start_signed_in_core_with(&root, Some(settings_path.clone()))?;
    assert_eq!(h.core.snapshot().cache.max_bytes, 200 * 1024 * 1024);

    let _ = h.core.dispatch(Command::SetCacheLimit { max_size_mb: 50 });
    assert!(wait_until(|| {
        h.core.snapshot().cache.max_bytes == 50 * 1024 * 1024
    }));
    let body =
        fs::read_to_string(&settings_path).map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("max_size_mb = 50"), "{body}");

    let _ = h.core.dispatch(Command::SetCacheLimit { max_size_mb: 0 });
    let _ = h.core.dispatch(Command::ClearCache);
    assert!(wait_until(|| { h.core.snapshot().cache.used_bytes == 0 }));
    assert_eq!(h.core.snapshot().cache.max_bytes, 50 * 1024 * 1024);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

fn jam_fixtures() -> claveso_core::testing::Fixtures {
    let mut fixtures = fixtures();
    fixtures.session.members = vec![
        SessionMember {
            user_id: Id::from(1),
            username: "alice".to_owned(),
            role: MemberRole::Owner,
        },
        SessionMember {
            user_id: Id::from(2),
            username: "bob".to_owned(),
            role: MemberRole::Contributor,
        },
    ];
    fixtures.invitations = Invitations {
        received: vec![Invitation {
            id: Id::from(42),
            session_id: Id::from(9),
            from: "bob".to_owned(),
            to: "alice".to_owned(),
            role: MemberRole::Controller,
            expires_at_ms: i64::MAX,
        }],
        sent: Vec::new(),
    };
    fixtures
}

#[test]
fn related_catalog_retries_pending_and_passes_sources() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-related-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();

    let first = artist(901, "First Related");
    let second = artist(902, "Second Related");
    server.set_similar_artists(
        Id::from(9),
        vec![
            Some(Related {
                items: vec![first.clone()],
                sources: vec!["lastfm".to_owned()],
                pending: true,
            }),
            Some(Related {
                items: vec![first, second],
                sources: vec!["lastfm".to_owned(), "deezer".to_owned()],
                pending: false,
            }),
        ],
    );
    let request = h.core.dispatch(Command::LoadSimilarArtists {
        artist_id: Id::from(9),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::SimilarArtistsLoaded { request_id, artist_id, related }
                if *request_id == request
                    && *artist_id == Id::from(9)
                    && related.pending
                    && related.items.len() == 1
                    && related.sources == ["lastfm"]
        ))
        .is_some(),
        "partial pending results must be emitted immediately"
    );
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::SimilarArtistsLoaded { request_id, related, .. }
                if *request_id == request
                    && !related.pending
                    && related.items.len() == 2
                    && related.sources == ["lastfm", "deezer"]
        ))
        .is_some(),
        "pending results must retry until the final answer and pass sources through"
    );

    server.set_artist_top_tracks(
        Id::from(12),
        vec![Some(Related {
            items: Vec::new(),
            sources: Vec::new(),
            pending: false,
        })],
    );
    let empty = h.core.dispatch(Command::LoadArtistTopTracks {
        artist_id: Id::from(12),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::ArtistTopTracksLoaded { request_id, related, .. }
                if *request_id == empty && !related.pending && related.items.is_empty()
        ))
        .is_some(),
        "an empty related result is still a successful reply"
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn related_catalog_drops_stale_replies_and_reports_missing_seeds() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-related-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();

    let stale_item = artist(903, "Stale");
    let fresh_item = artist(904, "Fresh");
    server.set_similar_artists(
        Id::from(10),
        vec![Some(Related {
            items: vec![stale_item],
            sources: Vec::new(),
            pending: true,
        })],
    );
    server.set_similar_artists(
        Id::from(11),
        vec![Some(Related {
            items: vec![fresh_item],
            sources: Vec::new(),
            pending: false,
        })],
    );
    let stale = h.core.dispatch(Command::LoadSimilarArtists {
        artist_id: Id::from(10),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::SimilarArtistsLoaded { request_id, related, .. }
                if *request_id == stale && related.pending
        ))
        .is_some()
    );
    let fresh = h.core.dispatch(Command::LoadSimilarArtists {
        artist_id: Id::from(11),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::SimilarArtistsLoaded { request_id, related, .. }
                if *request_id == fresh && !related.pending
        ))
        .is_some()
    );
    let deadline = Instant::now() + Duration::from_millis(450);
    while Instant::now() < deadline {
        if let Some(event) = events.recv_timeout(Duration::from_millis(50)) {
            assert!(
                !matches!(event, Event::SimilarArtistsLoaded { request_id, .. } if request_id == stale),
                "a newer related request must cancel the old pending retries"
            );
        }
    }

    server.set_similar_tracks(Id::from(101), vec![None]);
    let missing = h.core.dispatch(Command::LoadSimilarTracks {
        track_id: Id::from(101),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error { request_id: Some(id), error: CoreError::NotFound(_) }
                if *id == missing
        ))
        .is_some(),
        "a missing seed must report NotFound"
    );

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn related_replies_are_cancelled_on_discard() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-related-drop-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();
    server.set_artist_top_tracks(
        Id::from(10),
        vec![Some(Related {
            items: Vec::new(),
            sources: Vec::new(),
            pending: true,
        })],
    );
    let request = h.core.dispatch(Command::LoadArtistTopTracks {
        artist_id: Id::from(10),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::ArtistTopTracksLoaded { request_id, related, .. }
                if *request_id == request && related.pending
        ))
        .is_some()
    );
    let _ = h.core.dispatch(Command::DiscardRelated);
    let deadline = Instant::now() + Duration::from_millis(450);
    while Instant::now() < deadline {
        if let Some(event) = events.recv_timeout(Duration::from_millis(50)) {
            assert!(
                !matches!(event, Event::ArtistTopTracksLoaded { request_id, .. } if request_id == request),
                "discarding a related route must cancel its retries"
            );
        }
    }
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn related_replies_are_cancelled_on_sign_out() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-related-out-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();
    server.set_similar_tracks(
        Id::from(101),
        vec![Some(Related {
            items: Vec::new(),
            sources: Vec::new(),
            pending: true,
        })],
    );
    let request = h.core.dispatch(Command::LoadSimilarTracks {
        track_id: Id::from(101),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::SimilarTracksLoaded { request_id, related, .. }
                if *request_id == request && related.pending
        ))
        .is_some()
    );
    let _ = h.core.dispatch(Command::SignOut);
    let deadline = Instant::now() + Duration::from_millis(450);
    while Instant::now() < deadline {
        if let Some(event) = events.recv_timeout(Duration::from_millis(50)) {
            assert!(
                !matches!(event, Event::SimilarTracksLoaded { request_id, .. } if request_id == request),
                "signing out must cancel related retries"
            );
        }
    }
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn autoplay_appends_through_connect_and_maps_errors() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-autoplay-{}", Uuid::new_v4()));
    let base = fixtures();
    let extra = base.album_details[0].tracks[1].clone();
    let server = FakeServer::new(base);
    server.set_autoplay_tracks(vec![extra.clone()]);
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();
    let seed = AutoplaySeed::Track { id: Id::from(101) };

    let request = h.core.dispatch(Command::Autoplay {
        seed,
        limit: Some(10),
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::AutoplayCompleted { request_id, tracks }
                if *request_id == request
                    && tracks.len() == 1
                    && tracks[0].id == Id::from(102)
        ))
        .is_some()
    );
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .connect
            .session
            .queue
            .contains(&Id::from(102))
    }));
    assert!(server.autoplay_calls.lock().is_ok_and(|calls| {
        calls
            .iter()
            .any(|(called_seed, limit)| *called_seed == seed && *limit == Some(10))
    }));
    assert!(server.connect_commands.lock().is_ok_and(|commands| {
        !commands.iter().any(|command| {
            matches!(
                command,
                SessionCommand::Enqueue { .. } | SessionCommand::PlayQueue { .. }
            )
        })
    }));

    server.set_autoplay_tracks(Vec::new());
    let before = h.core.snapshot().connect.session.queue.clone();
    let empty = h.core.dispatch(Command::Autoplay {
        seed: AutoplaySeed::Artist { id: Id::from(9) },
        limit: None,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::AutoplayCompleted { request_id, tracks }
                if *request_id == empty && tracks.is_empty()
        ))
        .is_some(),
        "an empty autoplay result is a successful no-op"
    );
    assert_eq!(h.core.snapshot().connect.session.queue, before);

    let errors = [
        CoreError::NotConnected,
        CoreError::QueueForbidden,
        CoreError::QueueFull,
        CoreError::NotFound("Track not found".to_owned()),
        CoreError::Validation("Must be 1 to 50".to_owned()),
    ];
    for error in errors {
        server.fail_autoplay(Some(error.clone()));
        let request = h.core.dispatch(Command::Autoplay {
            seed,
            limit: Some(10),
        });
        assert!(
            wait_event(&events, |event| matches!(
                event,
                Event::Error { request_id: Some(id), error: returned }
                    if *id == request && *returned == error
            ))
            .is_some(),
            "autoplay error must reach the requesting UI: {error:?}"
        );
    }
    server.fail_autoplay(None);

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn jam_commands_update_invitations_and_roles() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-jam-{}", Uuid::new_v4()));
    let server = FakeServer::new(jam_fixtures());
    let h = start_signed_in_core_on(&root, server, None)?;
    let snapshot = h.core.snapshot();
    assert_eq!(snapshot.connect.invitations.received.len(), 1);
    assert!(snapshot.is_jam_host());
    assert!(!snapshot.is_jam_guest());

    let _ = h.core.dispatch(Command::InviteToSession {
        username: "carol".to_owned(),
        role: MemberRole::Contributor,
    });
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .connect
            .invitations
            .sent
            .iter()
            .any(|invitation| invitation.to == "carol")
    }));
    let sent_id = h.core.snapshot().connect.invitations.sent[0].id;
    let _ = h.core.dispatch(Command::DismissInvitation { id: sent_id });
    assert!(wait_until(|| {
        h.core.snapshot().connect.invitations.sent.is_empty()
    }));

    let _ = h.core.dispatch(Command::SetMemberRole {
        user_id: Id::from(2),
        role: MemberRole::Controller,
    });
    assert!(wait_until(|| {
        h.core
            .snapshot()
            .connect
            .session
            .members
            .iter()
            .any(|member| member.user_id == Id::from(2) && member.role == MemberRole::Controller)
    }));

    let _ = h.core.dispatch(Command::RemoveMember {
        user_id: Id::from(2),
    });
    assert!(wait_until(|| {
        h.core.snapshot().connect.session.members.len() == 1
    }));

    let _ = h.core.dispatch(Command::EndJam);
    assert!(wait_until(|| {
        h.server
            .jam_calls
            .lock()
            .map_or_else(|_| Vec::new(), |guard| guard.clone())
            .iter()
            .any(|call| call == "end")
    }));
    assert!(
        h.server
            .jam_calls
            .lock()
            .map_or_else(|_| Vec::new(), |guard| guard.clone())
            .iter()
            .any(|call| call.starts_with("invite:carol:"))
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn invite_accepts_unknown_usernames_and_reports_rate_limits() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-jam-rate-{}", Uuid::new_v4()));
    let server = FakeServer::new(jam_fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    let events = h.core.subscribe();

    let invite = h.core.dispatch(Command::InviteToSession {
        username: "nobody-by-that-name".to_owned(),
        role: MemberRole::Contributor,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::JamUpdated { request_id } if *request_id == invite
        ))
        .is_some(),
        "an unknown username must succeed with the synthetic invitation"
    );
    assert!(
        h.core
            .snapshot()
            .connect
            .invitations
            .sent
            .iter()
            .any(|invitation| invitation.to == "nobody-by-that-name")
    );
    assert!(server.jam_calls.lock().is_ok_and(|calls| {
        calls
            .iter()
            .any(|call| call == "invite:nobody-by-that-name:Contributor")
    }));

    server.rate_limit_invites.store(true, Ordering::SeqCst);
    let limited = h.core.dispatch(Command::InviteToSession {
        username: "another-user".to_owned(),
        role: MemberRole::Contributor,
    });
    assert!(
        wait_event(&events, |event| matches!(
            event,
            Event::Error {
                request_id: Some(id),
                error: CoreError::RateLimited { retry_after: Some(wait) },
            } if *id == limited && *wait == Duration::from_secs(60)
        ))
        .is_some(),
        "a 429 must surface as RateLimited with its retry-after"
    );
    assert!(
        h.core
            .snapshot()
            .connect
            .invitations
            .sent
            .iter()
            .all(|invitation| invitation.to != "another-user")
    );
    assert!(server.jam_calls.lock().is_ok_and(|calls| {
        !calls
            .iter()
            .any(|call| call.starts_with("invite:another-user"))
    }));

    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn jam_accept_and_leave_follow_connect_session_changes() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-jam-move-{}", Uuid::new_v4()));
    let server = FakeServer::new(jam_fixtures());
    let h = start_signed_in_core_on(&root, server, None)?;
    let _ = h
        .core
        .dispatch(Command::AcceptInvitation { id: Id::from(42) });
    assert!(wait_until(|| {
        let snapshot = h.core.snapshot();
        snapshot.connect.invitations.received.is_empty()
            && snapshot.connect.session.id == Id::from(9)
            && snapshot.is_jam_guest()
            && snapshot
                .connect
                .session
                .members
                .iter()
                .any(|member| member.role == MemberRole::Owner && member.username == "bob")
    }));

    let _ = h.core.dispatch(Command::LeaveJam);
    assert!(wait_until(|| {
        let snapshot = h.core.snapshot();
        snapshot.connect.session.id == Id::from(1)
            && snapshot.is_jam_host()
            && snapshot.connect.invitations.received.is_empty()
            && h.server
                .jam_calls
                .lock()
                .map_or_else(|_| Vec::new(), |guard| guard.clone())
                .iter()
                .any(|call| call == "leave")
    }));
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn jam_refresh_failure_is_reported_after_mutation() -> Result<(), CoreError> {
    let root = std::env::temp_dir().join(format!("claveso-core-jam-err-{}", Uuid::new_v4()));
    let server = FakeServer::new(fixtures());
    let h = start_signed_in_core_on(&root, Arc::clone(&server), None)?;
    server.fail_invitations.store(true, Ordering::SeqCst);
    let events = h.core.subscribe();
    let request = h.core.dispatch(Command::InviteToSession {
        username: "carol".to_owned(),
        role: MemberRole::Contributor,
    });
    assert!(
        wait_event(
            &events,
            |event| matches!(event, Event::Error { request_id: Some(id), .. } if *id == request)
        )
        .is_some()
    );
    assert!(
        server
            .jam_calls
            .lock()
            .is_ok_and(|calls| calls.iter().any(|call| call == "invite:carol:Contributor"))
    );
    h.core.shutdown();
    let _ = fs::remove_dir_all(&root);
    Ok(())
}
