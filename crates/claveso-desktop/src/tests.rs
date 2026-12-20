use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod artist_images;
mod autoplay;
mod favorites;
mod favorites_page;
mod filters;
mod genres;
mod jam;
mod m3u;
mod related;
mod smart;
mod tracks;

use claveso_core::protocol::{Id, SessionCommand};
use claveso_core::testing::FakeServer;
use claveso_core::{Command, CoreError, CoreHandle, Event, page_query};
use rune::{ChromeInsets, Env, Runtime, TextEdit};

use crate::fixtures::{fixtures, start_fake_core, start_fake_core_with_audio};
use crate::shell;
use crate::state::{AppState, Banner, COVER_LARGE, COVER_THUMB, Detail, Modal, Popover, Route};
use crate::theme::ThemeVariant;

fn mount_headless_app_with(
    server: Arc<FakeServer>,
) -> Result<(Runtime<AppState>, CoreHandle, Arc<FakeServer>, PathBuf), CoreError> {
    let (core, root) = start_fake_core(&server)?;
    let mut state = AppState::default();
    state.attach_image_cache(Arc::new(|| {}));
    state.attach_core(core.clone());
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(state, shell::view, (1440.0, 900.0), env);
    rt.frame(0.0);
    Ok((rt, core, server, root))
}

fn wait_state(rt: &mut Runtime<AppState>, mut pred: impl FnMut(&AppState) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if rt.state.poll_core() {
            rt.invalidate();
        }
        rt.frame(1.0 / 60.0);
        if pred(&rt.state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

#[test]
fn history_uses_the_embedded_track_without_a_track_fetch() -> Result<(), String> {
    let (mut rt, _core, server, root) = signed_in_app()?;
    rt.state.dispatch(Command::LoadHistory {
        query: page_query(None),
    });
    let embedded = Id::from(777);
    assert!(wait_state(&mut rt, |s| {
        s.library
            .history
            .iter()
            .any(|entry| entry.track_id == Some(embedded))
    }));
    assert!(
        rt.state.library.track_cache.contains_key(&embedded),
        "the track embedded in the history entry must seed the cache"
    );
    assert_eq!(
        server.track_fetches.load(Ordering::SeqCst),
        0,
        "history must not fetch tracks one by one"
    );
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

fn set_page_filter(rt: &mut Runtime<AppState>, text: &str) {
    rt.state.page_filter = TextEdit::new(text);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
}

fn tap(rt: &mut Runtime<AppState>, key: &str) -> Result<(), String> {
    // Hit boxes trail a state change by two frames; pressing earlier lands on the old layout.
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let (x, y) = rt
        .find(key)
        .ok_or_else(|| format!("element {key:?} not found in Rune tree"))?;
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    Ok(())
}

pub(crate) fn fill_smart_condition(
    editor: &mut crate::state::SmartEditor,
    path: &[usize],
    field: crate::state::smart::Field,
    op: crate::state::smart::Op,
    value: &str,
) {
    if let Some(condition) = editor.condition_mut(path) {
        condition.field = field;
        condition.op = op;
        condition.value = TextEdit::new(value);
    }
}

type SignedInApp = (Runtime<AppState>, CoreHandle, Arc<FakeServer>, PathBuf);

fn signed_in_app() -> Result<SignedInApp, String> {
    signed_in_app_with(FakeServer::new(fixtures()))
}

fn signed_in_app_with(server: Arc<FakeServer>) -> Result<SignedInApp, String> {
    let (mut rt, core, server, root) =
        mount_headless_app_with(server).map_err(|e| e.to_string())?;
    assert_eq!(rt.state.modal, Some(Modal::SignIn));
    assert!(rt.find("signin-modal").is_some());

    rt.state.sign_in.user = TextEdit::new("vinicius");
    rt.state.sign_in.pass = TextEdit::new("secret");
    rt.invalidate();
    tap(&mut rt, "signin-submit")?;
    assert!(
        wait_state(&mut rt, |s| {
            s.modal.is_none()
                && s.banner.is_none()
                && !s.library.albums.is_empty()
                && !s.library.playlists.is_empty()
                && s.covers
                    .image(crate::state::ImageOwner::Album, Id::from(55), COVER_THUMB)
                    .is_some()
        }),
        "expected Home to bootstrap albums, playlists, and decoded album cover after sign-in"
    );
    Ok((rt, core, server, root))
}

fn open_album(rt: &mut Runtime<AppState>) -> Result<(), String> {
    tap(rt, "home-album-55")?;
    assert_eq!(rt.state.route, Route::AlbumDetail(Id::from(55)));
    assert!(
        wait_state(rt, |s| {
            matches!(s.library.detail, Detail::Album(_))
                && s.covers
                    .has(crate::state::ImageOwner::Album, Id::from(55), COVER_LARGE)
        }),
        "expected AlbumDetail and large cover to load"
    );
    Ok(())
}

fn play_album(rt: &mut Runtime<AppState>) -> Result<(), String> {
    tap(rt, "album-play-btn")?;
    assert!(
        wait_state(rt, |s| s.snapshot.now_playing.track.is_some()),
        "expected Player Bar to show active track"
    );
    Ok(())
}

#[test]
fn headless_rune_desktop_sign_in_browse_play_song_and_transfer() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;

    tap(&mut rt, "filter-Albums")?;
    assert!(rt.find("home-albums-row").is_some());
    assert!(rt.find("home-playlists-row").is_none());
    tap(&mut rt, "filter-All")?;
    assert!(rt.find("home-playlists-row").is_some());

    tap(&mut rt, "sidebar-new-playlist")?;
    assert_eq!(rt.state.modal, Some(Modal::NewPlaylist));
    assert!(rt.find("playlist-name-modal").is_some());
    tap(&mut rt, "playlist-name-cancel")?;
    assert_eq!(rt.state.modal, None);

    open_album(&mut rt)?;
    assert!(rt.find("album-detail-2col").is_some());
    assert!(rt.find("album-right-art").is_some());
    play_album(&mut rt)?;

    tap(&mut rt, "player-now-playing")?;
    assert_eq!(rt.state.route, Route::SongDetail(Id::from(101)));
    assert!(
        wait_state(&mut rt, |s| s
            .library
            .track_lyrics
            .contains_key(&Id::from(101))),
        "expected SongDetail to load synced lyrics"
    );
    assert!(rt.find("song-hero").is_some());
    assert!(rt.find("song-credit-preview-0").is_some());

    tap(&mut rt, "player-devices-btn")?;
    assert_eq!(rt.state.popover, Some(Popover::Devices));
    tap(&mut rt, "device-88")?;
    assert!(
        wait_state(&mut rt, |_| {
            server.received(&SessionCommand::TransferTo {
                device_id: Id::from(88),
            })
        }),
        "expected TransferTo device 88"
    );

    tap(&mut rt, "top-profile")?;
    assert_eq!(rt.state.popover, Some(Popover::Profile));
    assert!(rt.find("profile-popover").is_some());
    assert!(rt.find("profile-add-btn").is_some());
    assert!(rt.find("profile-account-btn").is_some());
    assert!(rt.find("profile-signout-btn").is_some());

    tap(&mut rt, "profile-theme-btn")?;
    assert!(
        wait_state(&mut rt, |s| s.theme.variant == ThemeVariant::Light),
        "expected the theme toggle to persist through core"
    );

    tap(&mut rt, "profile-settings-btn")?;
    assert_eq!(rt.state.popover, None);
    assert_eq!(rt.state.route, Route::Settings);
    assert!(rt.find("settings-audio-card").is_some());
    assert!(rt.find("settings-appearance-card").is_some());
    assert!(rt.find("settings-connect-card").is_some());
    assert!(rt.find("settings-preamp").is_some());
    assert!(rt.find("settings-client-version").is_some());
    assert!(rt.find("settings-server-version").is_some());

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn album_filter_add_to_playlist_and_player_links() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    open_album(&mut rt)?;
    assert!(rt.find("album-meta-artist-10").is_some());

    set_page_filter(&mut rt, "no such song");
    assert!(rt.find("album-track-101").is_none());
    set_page_filter(&mut rt, "INSTANT");
    assert!(rt.find("album-track-101").is_some());
    set_page_filter(&mut rt, "");

    tap(&mut rt, "album-track-101-add")?;
    assert_eq!(rt.state.modal, Some(Modal::AddToPlaylist));
    assert_eq!(rt.state.pending_tracks, vec![Id::from(101)]);
    tap(&mut rt, "add-to-playlist-300")?;
    assert_eq!(rt.state.modal, None);
    assert!(
        wait_state(&mut rt, |s| {
            s.library
                .playlists
                .iter()
                .any(|p| p.id == Id::from(300) && p.track_count == Some(2))
        }),
        "expected the track to be appended to Late Night Vinyl"
    );

    play_album(&mut rt)?;
    tap(&mut rt, "player-add-btn")?;
    assert_eq!(rt.state.modal, Some(Modal::AddToPlaylist));
    tap(&mut rt, "add-to-new-playlist")?;
    assert_eq!(rt.state.modal, Some(Modal::NewPlaylist));
    rt.state.playlist_name = TextEdit::new("Roadtrip");
    rt.invalidate();
    tap(&mut rt, "playlist-name-submit")?;
    assert!(
        wait_state(&mut rt, |s| {
            s.library
                .playlists
                .iter()
                .any(|p| p.name == "Roadtrip" && p.track_count == Some(1))
        }),
        "expected a new playlist created with the playing track"
    );

    tap(&mut rt, "player-artist-10")?;
    assert_eq!(rt.state.route, Route::ArtistDetail(Id::from(10)));
    tap(&mut rt, "player-album")?;
    assert_eq!(rt.state.route, Route::AlbumDetail(Id::from(55)));

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

fn seek_count(server: &FakeServer) -> usize {
    server.connect_commands.lock().map_or(0, |g| {
        g.iter()
            .filter(|c| matches!(c, SessionCommand::Seek { .. }))
            .count()
    })
}

#[test]
fn add_profile_modal_stays_open_and_profile_switch_resets_library() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    open_album(&mut rt)?;
    assert_ne!(rt.state.history_stack.len(), 0);

    tap(&mut rt, "top-profile")?;
    tap(&mut rt, "profile-add-btn")?;
    assert_eq!(rt.state.modal, Some(Modal::SignIn));
    let _ = core.dispatch(claveso_core::Command::SetVolume { volume: 40 });
    for _ in 0..20 {
        rt.state.poll_core();
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        rt.state.modal,
        Some(Modal::SignIn),
        "add-profile dialog must survive wakeups while signed in"
    );

    rt.state.sign_in.label = TextEdit::new("Work");
    rt.state.sign_in.user = TextEdit::new("vinicius");
    rt.state.sign_in.pass = TextEdit::new("secret");
    rt.invalidate();
    tap(&mut rt, "signin-submit")?;
    assert!(
        wait_state(&mut rt, |s| {
            s.bootstrapped_profile
                .as_ref()
                .is_some_and(|p| p.as_str() == "work")
                && s.modal.is_none()
        }),
        "expected the dialog to close once the new profile signed in"
    );
    assert_eq!(rt.state.route, Route::Home);
    assert_eq!(rt.state.history_stack.len(), 0);
    assert!(matches!(rt.state.library.detail, Detail::None));

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn waveform_progress_draws_peaks_and_falls_back_to_the_slider() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    open_album(&mut rt)?;
    play_album(&mut rt)?;
    assert!(
        wait_state(&mut rt, |s| s.snapshot.now_playing.waveform.is_some()),
        "expected the current track's waveform in the snapshot"
    );
    rt.frame(1.0 / 60.0);
    let rect = |rt: &Runtime<AppState>, key: &str| -> Result<[f32; 4], String> {
        rt.presented(key)
            .map(|(r, _)| r)
            .ok_or_else(|| format!("missing {key:?}"))
    };
    let first = rect(&rt, "progress-bar-0")?;
    let tall = rect(&rt, "progress-bar-11")?;
    assert!(
        tall[3] > first[3] + 5.0,
        "waveform bars should scale with the peaks: first={first:?} tall={tall:?}"
    );
    assert!(rect(&rt, "player-progress").is_ok());

    let _ = core.dispatch(Command::SetWaveform { enabled: false });
    assert!(
        wait_state(&mut rt, |s| {
            !s.snapshot.ui.waveform && s.snapshot.now_playing.waveform.is_none()
        }),
        "disabling the waveform should clear the current shape"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("progress-bar-0").is_none(),
        "the plain slider renders when the waveform is turned off"
    );
    assert!(rect(&rt, "player-progress").is_ok());

    let _ = core.dispatch(Command::SetWaveform { enabled: true });
    assert!(
        wait_state(&mut rt, |s| {
            s.snapshot.ui.waveform && s.snapshot.now_playing.waveform.is_some()
        }),
        "enabling the waveform should load it for the current track"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rect(&rt, "progress-bar-0").is_ok());

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

fn synced_playlist_fixtures() -> claveso_core::testing::Fixtures {
    let mut base = fixtures();
    let tracks = base.album_details[0].tracks.clone();
    let mut synced = claveso_core::testing::playlist(310, "Library Mix", &tracks[..1]);
    synced.playlist.library_id = Some(Id::from(1));
    synced.playlist.source_path = Some("mix.m3u".to_owned());
    base.playlists.push(synced);
    base
}

#[test]
fn synced_playlist_is_read_only_and_hidden_from_add_to_playlist() -> Result<(), String> {
    for (w, h) in [(960.0, 640.0), (1220.0, 760.0), (1440.0, 900.0)] {
        let server = FakeServer::new(synced_playlist_fixtures());
        let (core, root) = start_fake_core(&server).map_err(|e| e.to_string())?;
        let mut state = AppState::default();
        state.attach_image_cache(Arc::new(|| {}));
        state.attach_core(core.clone());
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(state, shell::view, (w, h), env);
        rt.frame(0.0);
        rt.state.sign_in.user = TextEdit::new("vinicius");
        rt.state.sign_in.pass = TextEdit::new("secret");
        rt.invalidate();
        tap(&mut rt, "signin-submit")?;
        assert!(
            wait_state(&mut rt, |s| s.modal.is_none()
                && s.library.playlists.iter().any(|p| p.id == Id::from(310))),
            "expected the synced playlist after sign-in at {w}x{h}"
        );

        rt.state.navigate(Route::PlaylistDetail(Id::from(310)));
        assert!(
            wait_state(&mut rt, |s| matches!(
                &s.library.detail,
                Detail::Playlist(detail) if detail.playlist.id == Id::from(310)
            )),
            "expected synced playlist detail at {w}x{h}"
        );
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        assert!(
            rt.find("playlist-play-btn").is_some(),
            "play must stay available at {w}x{h}"
        );
        assert!(
            rt.find("playlist-export-btn").is_some(),
            "synced playlists must stay exportable at {w}x{h}"
        );
        for key in [
            "playlist-rename-btn",
            "playlist-delete-btn",
            "playlist-edit-rules-btn",
        ] {
            assert!(
                rt.find(key).is_none(),
                "read-only playlist must not show {key} at {w}x{h}"
            );
        }

        rt.state.start_add_to_playlist(vec![Id::from(101)]);
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("add-to-playlist-300").is_some());
        assert!(
            rt.find("add-to-playlist-310").is_none(),
            "synced playlist must not be an add destination at {w}x{h}"
        );

        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn disappeared_playlist_detail_returns_to_the_list_with_an_error() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    rt.state.navigate(Route::PlaylistDetail(Id::from(300)));
    assert!(wait_state(&mut rt, |s| matches!(
        &s.library.detail,
        Detail::Playlist(detail) if detail.playlist.id == Id::from(300)
    )));
    server.remove_playlist(Id::from(300));
    rt.state.navigate(Route::PlaylistDetail(Id::from(300)));
    assert!(
        wait_state(&mut rt, |s| {
            let expected = s.locale().t("common.playlist_missing").to_string();
            s.route == Route::Playlists
                && matches!(&s.banner, Some(crate::state::Banner::Error(text)) if *text == expected)
        }),
        "a vanished playlist must leave its detail with a localized error"
    );
    assert!(matches!(rt.state.library.detail, Detail::None));
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn slider_drag_seeks_once_on_release_and_playlist_can_be_renamed_and_deleted() -> Result<(), String>
{
    let (mut rt, core, server, root) = signed_in_app()?;
    open_album(&mut rt)?;
    play_album(&mut rt)?;

    let before = seek_count(&server);
    rt.frame(1.0 / 60.0);
    let (x, y) = rt
        .find("player-progress")
        .ok_or("progress slider not found")?;
    rt.pointer_down(x - 40.0, y);
    for step in 1_u8..=8 {
        rt.pointer_move(x - 40.0 + 10.0 * f32::from(step), y);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.scrub.is_some(), "drag should preview locally");
    rt.pointer_up(x + 40.0, y);
    rt.frame(1.0 / 60.0);
    assert!(
        wait_state(&mut rt, |_| seek_count(&server) > before),
        "expected a seek on release"
    );
    assert_eq!(seek_count(&server), before + 1);
    assert!(rt.state.scrub.is_none());

    rt.state.navigate(Route::PlaylistDetail(Id::from(300)));
    assert!(
        wait_state(&mut rt, |s| matches!(s.library.detail, Detail::Playlist(_))),
        "expected playlist detail"
    );
    tap(&mut rt, "playlist-rename-btn")?;
    assert_eq!(rt.state.modal, Some(Modal::RenamePlaylist(Id::from(300))));
    assert_eq!(rt.state.playlist_name.text, "Late Night Vinyl");
    rt.state.playlist_name = TextEdit::new("After Hours");
    rt.invalidate();
    tap(&mut rt, "playlist-name-submit")?;
    assert!(
        wait_state(&mut rt, |s| s
            .library
            .playlists
            .iter()
            .any(|p| p.name == "After Hours")),
        "expected rename to round-trip through core revisions"
    );

    tap(&mut rt, "playlist-delete-btn")?;
    assert_eq!(
        rt.state.modal,
        Some(Modal::ConfirmDeletePlaylist(Id::from(300)))
    );
    tap(&mut rt, "delete-playlist-confirm")?;
    assert!(
        wait_state(&mut rt, |s| s.library.playlists.is_empty()),
        "expected the playlist to be deleted"
    );
    assert_ne!(rt.state.route, Route::PlaylistDetail(Id::from(300)));
    assert!(
        !rt.state
            .history_stack
            .contains(&Route::PlaylistDetail(Id::from(300)))
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn global_shortcuts_match_the_tui_keymap() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    let base = core.snapshot().connect.session.volume;
    for key in ["-", "-", "-", "z", "x"] {
        crate::input::run(
            &mut rt.state,
            crate::input::KEYMAP
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, a)| *a)
                .ok_or("missing binding")?,
        );
    }
    assert!(
        wait_state(&mut rt, |_| server.received(&SessionCommand::SetRepeat {
            repeat: claveso_core::protocol::Repeat::All
        })),
        "expected repeat to cycle"
    );
    assert!(server.received(&SessionCommand::SetShuffle { enabled: true }));
    assert!(server.received(&SessionCommand::SetVolume {
        volume: base.saturating_sub(15)
    }));

    crate::input::run(&mut rt.state, crate::input::KeyAction::Help);
    assert_eq!(rt.state.modal, Some(Modal::Help));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("help-modal").is_some());

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn windows_caption_insets_clear_profile_button() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    let (x_default, _) = rt
        .find("top-profile")
        .ok_or("top-profile button not found")?;

    let mut insets = ChromeInsets::default();
    insets.trailing = 138.0;
    insets.height = 56.0;
    rt.set_chrome_insets(insets);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }

    let (x_windows, _) = rt
        .find("top-profile")
        .ok_or("top-profile button not found with caption insets")?;
    assert!(
        x_windows < x_default - 120.0,
        "expected top-profile ({x_windows}) to shift left of Windows caption buttons (default {x_default})"
    );
    assert!(
        x_windows < 1440.0 - insets.trailing,
        "expected top-profile ({x_windows}) to stay clear of trailing caption inset"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn album_detail_scrolls_to_reach_later_tracks() -> Result<(), String> {
    for (w, h) in [(960.0, 640.0), (1440.0, 900.0)] {
        let server = FakeServer::new(fixtures());
        let (core, root) = start_fake_core(&server).map_err(|e| e.to_string())?;
        let mut state = AppState::default();
        state.attach_image_cache(Arc::new(|| {}));
        state.attach_core(core.clone());
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(state, shell::view, (w, h), env);
        rt.frame(0.0);

        rt.state.sign_in.user = TextEdit::new("vinicius");
        rt.state.sign_in.pass = TextEdit::new("secret");
        rt.invalidate();
        tap(&mut rt, "signin-submit")?;
        assert!(
            wait_state(&mut rt, |s| s.modal.is_none()
                && !s.library.albums.is_empty()),
            "expected sign-in at {w}x{h}"
        );

        let artist = claveso_core::testing::artist_ref(10, "Vitor Brauer");
        let album = claveso_core::testing::album(99, "Long Album", &artist);
        let tracks: Vec<_> = (1..=34_i64)
            .map(|n| claveso_core::testing::track(1000 + n, &format!("Track {n}"), &album))
            .collect();
        rt.state.library.detail =
            Detail::Album(Box::new(claveso_core::testing::album_detail(album, tracks)));
        rt.state.route = Route::AlbumDetail(Id::from(99));
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);

        let (_, y_play_before) = rt
            .find("album-play-btn")
            .ok_or("play button not found in album detail")?;
        let (_, y_cover_before) = rt
            .find("album-right-art")
            .ok_or("album cover not found in album detail")?;
        let (x, y_before) = rt
            .find("album-track-1034")
            .ok_or("last track not found in album detail")?;
        let (mid_x, mid_y) = rt
            .find("album-track-1002")
            .ok_or("second track not found in album detail")?;
        rt.window_wheel(mid_x, mid_y, -1200.0);
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }

        let (_, y_after) = rt
            .find("album-track-1034")
            .ok_or("last track not found after scrolling")?;
        let (_, y_play_after) = rt
            .find("album-play-btn")
            .ok_or("play button not found after scrolling")?;
        let (_, y_cover_after) = rt
            .find("album-right-art")
            .ok_or("album cover not found after scrolling")?;
        assert!(
            y_after < y_before - 200.0,
            "expected last track at {w}x{h} (x={x}) to scroll upward (before={y_before}, after={y_after})"
        );
        assert!(
            (y_play_after - y_play_before).abs() < 0.5,
            "expected album actions at {w}x{h} to stay pinned (before={y_play_before}, after={y_play_after})"
        );
        assert!(
            (y_cover_after - y_cover_before).abs() < 0.5,
            "expected album cover at {w}x{h} to stay pinned (before={y_cover_before}, after={y_cover_after})"
        );

        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

const LAYOUT_SIZES: [(f32, f32); 4] = [
    (960.0, 640.0),
    (1180.0, 760.0),
    (1220.0, 760.0),
    (1440.0, 900.0),
];

#[test]
fn responsive_layouts_fit_across_window_sizes() -> Result<(), String> {
    let cases = claveso_core::i18n::Locale::ALL
        .into_iter()
        .flat_map(|locale| LAYOUT_SIZES.map(|(w, h)| (locale, w, h)));
    for (locale, w, h) in cases {
        let server = FakeServer::new(fixtures());
        let (core, root) = start_fake_core(&server).map_err(|e| e.to_string())?;
        let mut state = AppState::default();
        state.attach_image_cache(Arc::new(|| {}));
        state.attach_core(core.clone());
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(state, shell::view, (w, h), env);
        rt.frame(0.0);
        use_locale(&mut rt, &core, locale);

        rt.state.sign_in.user = TextEdit::new("vinicius");
        rt.state.sign_in.pass = TextEdit::new("secret");
        rt.invalidate();
        tap(&mut rt, "signin-submit")?;
        assert!(
            wait_state(&mut rt, |s| s.modal.is_none()
                && !s.library.albums.is_empty()),
            "expected sign-in at {w}x{h}"
        );

        open_album(&mut rt)?;
        play_album(&mut rt)?;
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);

        let rect = |rt: &Runtime<AppState>, key: &str| -> Result<[f32; 4], String> {
            rt.presented(key)
                .map(|(r, _)| r)
                .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))
        };

        assert_chrome_fits(&rt, w, h)?;
        let bar = rect(&rt, "floating-player-bar")?;
        let devices = rect(&rt, "player-devices-btn")?;
        let progress = rect(&rt, "player-progress")?;
        let now_playing = rect(&rt, "player-now-playing")?;
        assert!(
            devices[0] + devices[2] <= bar[0] + bar[2] + 1.0,
            "devices button overflowed player bar at {w}x{h}: devices={devices:?} bar={bar:?}"
        );
        assert!(
            progress[2] >= 120.0,
            "progress slider collapsed at {w}x{h}: progress={progress:?}"
        );
        let progress_overlaps_now = progress[0] < now_playing[0] + now_playing[2]
            && progress[0] + progress[2] > now_playing[0]
            && progress[1] < now_playing[1] + now_playing[3]
            && progress[1] + progress[3] > now_playing[1];
        assert!(
            !progress_overlaps_now,
            "progress slider overlapped now playing at {w}x{h}: progress={progress:?} now={now_playing:?}"
        );

        let pane = rect(&rt, "main-pane")?;
        let heading = rect(&rt, "album-heading")?;
        let search = rect(&rt, "album-search")?;
        let cover = rect(&rt, "album-right-art")?;
        let track = rect(&rt, "album-track-101")?;
        assert!(
            heading[3] < 200.0,
            "album heading stretched vertically at {w}x{h}: heading={heading:?}"
        );
        assert!(
            search[0] + search[2] <= pane[0] + pane[2] + 1.0,
            "album search overflowed main pane at {w}x{h}: search={search:?} pane={pane:?}"
        );
        let search_overlaps_cover = search[0] < cover[0] + cover[2]
            && search[0] + search[2] > cover[0]
            && search[1] < cover[1] + cover[3]
            && search[1] + search[3] > cover[1];
        assert!(
            !search_overlaps_cover,
            "album search overlapped cover at {w}x{h}: search={search:?} cover={cover:?}"
        );
        assert!(
            track[0] + track[2] <= pane[0] + pane[2] + 1.0,
            "album track row overflowed main pane at {w}x{h}: track={track:?} pane={pane:?}"
        );
        assert!(
            track[2] >= 520.0,
            "album track row too narrow at {w}x{h}: track={track:?}"
        );

        tap(&mut rt, "player-volume-btn")?;
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        let vol = rect(&rt, "volume-popover")?;
        assert!(
            vol[1] + vol[3] <= bar[1] + 1.0,
            "volume popover overlapped player bar at {w}x{h}: vol={vol:?} bar={bar:?}"
        );
        assert!(
            vol[0] >= 0.0 && vol[0] + vol[2] <= w + 1.0,
            "volume popover clipped outside window at {w}x{h}: vol={vol:?}"
        );

        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

fn use_locale(rt: &mut Runtime<AppState>, core: &CoreHandle, locale: claveso_core::i18n::Locale) {
    let _ = core.dispatch(Command::SetLocale {
        locale: Some(locale),
    });
    assert!(
        wait_state(rt, |s| s.snapshot.ui.locale() == locale),
        "expected {locale:?}"
    );
}

fn assert_chrome_fits(rt: &Runtime<AppState>, w: f32, h: f32) -> Result<(), String> {
    let locale = rt.state.snapshot.ui.locale();
    let rect = |key: &str| -> Result<[f32; 4], String> {
        rt.presented(key)
            .map(|(r, _)| r)
            .ok_or_else(|| format!("missing {key:?} in {locale:?} at {w}x{h}"))
    };
    let sidebar = rect("left-sidebar")?;
    for key in [
        "nav-playlists",
        "nav-albums",
        "nav-favorites",
        "nav-history",
    ] {
        let item = rect(key)?;
        assert!(
            item[0] + item[2] <= sidebar[0] + sidebar[2] + 1.0,
            "{key} overflowed the sidebar in {locale:?} at {w}x{h}: {item:?} sidebar={sidebar:?}"
        );
    }
    let profile = rect("top-profile")?;
    assert!(
        profile[0] + profile[2] <= w + 1.0,
        "profile button clipped in {locale:?} at {w}x{h}: {profile:?}"
    );
    Ok(())
}

fn scroll_into_pane(rt: &mut Runtime<AppState>, key: &str, pane: [f32; 4]) -> Result<(), String> {
    for _ in 0..40 {
        let r = rt
            .presented(key)
            .map(|(r, _)| r)
            .ok_or_else(|| format!("missing {key:?}"))?;
        let bar_top = rt
            .presented("floating-player-bar")
            .map_or(f32::MAX, |(bar, _)| bar[1]);
        if r[1] + r[3] <= (pane[1] + pane[3]).min(bar_top) {
            return Ok(());
        }
        rt.window_wheel(pane[0] + pane[2] / 2.0, pane[1] + pane[3] / 2.0, -120.0);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    }
    Err(format!("{key:?} never scrolled into the main pane"))
}

fn signed_in_with_audio(
    audio: Arc<claveso_core::testing::FakeAudioBackend>,
    w: f32,
    h: f32,
) -> Result<(Runtime<AppState>, CoreHandle, PathBuf), String> {
    let server = FakeServer::new(fixtures());
    let (core, root) =
        start_fake_core_with_audio(&server, audio as Arc<dyn claveso_core::AudioBackend>)
            .map_err(|e| e.to_string())?;
    let mut state = AppState::default();
    state.attach_image_cache(Arc::new(|| {}));
    state.attach_core(core.clone());
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(state, shell::view, (w, h), env);
    rt.frame(0.0);
    rt.state.sign_in.user = TextEdit::new("vinicius");
    rt.state.sign_in.pass = TextEdit::new("secret");
    rt.invalidate();
    tap(&mut rt, "signin-submit")?;
    assert!(
        wait_state(&mut rt, |s| s.modal.is_none()),
        "expected sign-in at {w}x{h}"
    );
    Ok((rt, core, root))
}

fn assert_storage_settings_drive_core(
    rt: &mut Runtime<AppState>,
    w: f32,
    h: f32,
) -> Result<(), String> {
    let rect = |rt: &Runtime<AppState>, key: &str| -> Result<[f32; 4], String> {
        rt.presented(key)
            .map(|(r, _)| r)
            .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))
    };
    let pane = rect(rt, "main-pane")?;
    for key in [
        "settings-storage-card",
        "settings-cache-usage",
        "settings-cache-limit",
    ] {
        let r = rect(rt, key)?;
        assert!(
            r[0] >= pane[0] - 1.0 && r[0] + r[2] <= pane[0] + pane[2] + 1.0,
            "{key} overflowed the main pane at {w}x{h}: {r:?} pane={pane:?}"
        );
    }
    scroll_into_pane(rt, "cache-limit-500", pane)?;
    rt.try_click("cache-limit-500").map_err(|e| e.to_string())?;
    assert!(
        wait_state(rt, |s| s.snapshot.cache.max_bytes == 500 * 1024 * 1024),
        "expected the cache limit to reach core at {w}x{h}"
    );
    scroll_into_pane(rt, "settings-clear-cache", pane)?;
    rt.try_click("settings-clear-cache")
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[test]
fn language_settings_fit_and_drive_core_across_window_sizes() -> Result<(), String> {
    use claveso_core::i18n::Locale;

    for (w, h) in [(960.0, 640.0), (1220.0, 760.0), (1440.0, 900.0)] {
        let audio = Arc::new(claveso_core::testing::FakeAudioBackend::default());
        let (mut rt, core, root) = signed_in_with_audio(audio, w, h)?;
        tap(&mut rt, "top-profile")?;
        tap(&mut rt, "profile-settings-btn")?;
        assert_eq!(rt.state.route, Route::Settings);

        let pane = rt
            .presented("main-pane")
            .map(|(r, _)| r)
            .ok_or_else(|| format!("missing main-pane at {w}x{h}"))?;
        for key in ["language-system", "language-en", "language-pt-BR"] {
            scroll_into_pane(&mut rt, key, pane)?;
            let r = rt
                .presented(key)
                .map(|(r, _)| r)
                .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))?;
            assert!(
                r[0] >= pane[0] - 1.0 && r[0] + r[2] <= pane[0] + pane[2] + 1.0,
                "{key} overflowed the main pane at {w}x{h}: {r:?} pane={pane:?}"
            );
        }

        rt.try_click("language-pt-BR").map_err(|e| e.to_string())?;
        assert!(
            wait_state(&mut rt, |s| s.snapshot.ui.locale() == Locale::PtBr),
            "expected the language choice to reach core at {w}x{h}"
        );
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        for key in [
            "settings-audio-card",
            "settings-rg",
            "settings-appearance-card",
            "settings-language",
            "settings-waveform",
            "settings-storage-card",
            "settings-cache-usage",
            "settings-connect-card",
            "settings-flush-history",
        ] {
            let r = rt
                .presented(key)
                .map(|(r, _)| r)
                .ok_or_else(|| format!("missing {key:?} in pt-BR at {w}x{h}"))?;
            assert!(
                r[0] >= pane[0] - 1.0 && r[0] + r[2] <= pane[0] + pane[2] + 1.0,
                "{key} overflowed the main pane in pt-BR at {w}x{h}: {r:?} pane={pane:?}"
            );
        }
        rt.try_click("language-system").map_err(|e| e.to_string())?;
        assert!(
            wait_state(&mut rt, |s| s.snapshot.ui.locale_choice.is_none()),
            "expected following the system to reach core at {w}x{h}"
        );

        for key in ["settings-waveform", "waveform-on", "waveform-off"] {
            scroll_into_pane(&mut rt, key, pane)?;
            let r = rt
                .presented(key)
                .map(|(r, _)| r)
                .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))?;
            assert!(
                r[0] >= pane[0] - 1.0 && r[0] + r[2] <= pane[0] + pane[2] + 1.0,
                "{key} overflowed the main pane at {w}x{h}: {r:?} pane={pane:?}"
            );
        }
        rt.try_click("waveform-off").map_err(|e| e.to_string())?;
        assert!(
            wait_state(&mut rt, |s| !s.snapshot.ui.waveform),
            "expected the waveform switch to reach core at {w}x{h}"
        );
        scroll_into_pane(&mut rt, "waveform-on", pane)?;
        rt.try_click("waveform-on").map_err(|e| e.to_string())?;
        assert!(
            wait_state(&mut rt, |s| s.snapshot.ui.waveform),
            "expected re-enabling the waveform to reach core at {w}x{h}"
        );

        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn devices_popover_and_storage_settings_fit_and_drive_core_across_window_sizes()
-> Result<(), String> {
    use claveso_core::{OutputDevice, OutputKind};

    let devices = vec![
        OutputDevice {
            id: "builtin".to_owned(),
            name: "MacBook Pro Speakers".to_owned(),
            kind: OutputKind::Speakers,
            is_default: true,
        },
        OutputDevice {
            id: "headphones".to_owned(),
            name: "External Headphones".to_owned(),
            kind: OutputKind::Headphones,
            is_default: false,
        },
        OutputDevice {
            id: "usb-apollo".to_owned(),
            name: "Universal Audio Apollo Twin X USB Thunderbolt Interface".to_owned(),
            kind: OutputKind::Usb,
            is_default: false,
        },
        OutputDevice {
            id: "airplay".to_owned(),
            name: "Living Room AirPlay Speaker Group".to_owned(),
            kind: OutputKind::Network,
            is_default: false,
        },
    ];
    for (w, h) in [(960.0, 640.0), (1220.0, 760.0), (1440.0, 900.0)] {
        let audio = Arc::new(claveso_core::testing::FakeAudioBackend::default());
        audio.set_output_devices(devices.clone());
        let (mut rt, core, root) = signed_in_with_audio(audio, w, h)?;

        rt.try_click("player-devices-btn")
            .map_err(|e| e.to_string())?;
        assert_eq!(rt.state.popover, Some(Popover::Devices));
        assert!(
            wait_state(&mut rt, |s| s.snapshot.playback.output_devices.len()
                == devices.len()),
            "expected the device list at {w}x{h}"
        );
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);

        let rect = |rt: &Runtime<AppState>, key: &str| -> Result<[f32; 4], String> {
            rt.presented(key)
                .map(|(r, _)| r)
                .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))
        };
        let popover = rect(&rt, "devices-popover")?;
        let bar = rect(&rt, "floating-player-bar")?;
        assert!(
            popover[0] >= 0.0 && popover[0] + popover[2] <= w + 1.0 && popover[1] >= 0.0,
            "devices popover clipped outside window at {w}x{h}: {popover:?}"
        );
        assert!(
            popover[1] + popover[3] <= bar[1] + 1.0,
            "devices popover overlapped player bar at {w}x{h}: {popover:?} bar={bar:?}"
        );
        let inside =
            |r: [f32; 4]| r[0] >= popover[0] - 1.0 && r[0] + r[2] <= popover[0] + popover[2] + 1.0;
        let mut keys = vec![
            "devices-now".to_owned(),
            "output-system-default".to_owned(),
            "devices-audio-settings".to_owned(),
        ];
        keys.extend(devices.iter().map(|d| format!("output-device-{}", d.id)));
        for key in &keys {
            let r = rect(&rt, key)?;
            assert!(
                inside(r),
                "{key} overflowed the popover at {w}x{h}: {r:?} popover={popover:?}"
            );
        }

        rt.try_click("output-device-headphones")
            .map_err(|e| e.to_string())?;
        assert!(
            wait_state(&mut rt, |s| s.snapshot.playback.output_device.as_deref()
                == Some("headphones")),
            "expected the device choice to reach core at {w}x{h}"
        );
        assert_eq!(rt.state.popover, None);

        rt.try_click("player-devices-btn")
            .map_err(|e| e.to_string())?;
        rt.try_click("devices-audio-settings")
            .map_err(|e| e.to_string())?;
        assert_eq!(rt.state.route, Route::Settings);
        assert!(rt.find("settings-output-device").is_none());
        assert_storage_settings_drive_core(&mut rt, w, h)?;

        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn route_entry_reloads_lists_and_missing_details_return_with_errors() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    assert!(wait_state(&mut rt, |s| !s.library.albums.is_empty()
        && !s.library.artists.is_empty()
        && !s.library.tracks.is_empty()));
    let albums_before = server.album_fetches.load(Ordering::SeqCst);
    let artists_before = server.artist_fetches.load(Ordering::SeqCst);
    let tracks_before = server.track_page_fetches.load(Ordering::SeqCst);

    rt.state.navigate(Route::Albums);
    assert!(
        wait_state(&mut rt, |s| {
            s.route == Route::Albums && !s.library.albums.is_empty()
        }),
        "expected Albums route"
    );
    assert!(
        wait_state(&mut rt, |_| {
            server.album_fetches.load(Ordering::SeqCst) > albums_before
        }),
        "re-entering Albums must reload the list"
    );

    rt.state.navigate(Route::Home);
    assert!(
        wait_state(&mut rt, |_| {
            server.album_fetches.load(Ordering::SeqCst) > albums_before + 1
                && server.artist_fetches.load(Ordering::SeqCst) > artists_before
                && server.track_page_fetches.load(Ordering::SeqCst) > tracks_before
        }),
        "returning Home must reload the library lists"
    );

    for (route, fallback, key) in [
        (
            Route::AlbumDetail(Id::from(55)),
            Route::Albums,
            "common.album_missing",
        ),
        (
            Route::ArtistDetail(Id::from(10)),
            Route::Artists,
            "common.artist_missing",
        ),
        (
            Route::PlaylistDetail(Id::from(300)),
            Route::Playlists,
            "common.playlist_missing",
        ),
        (
            Route::SongDetail(Id::from(101)),
            Route::Tracks,
            "common.track_missing",
        ),
    ] {
        rt.state.navigate(route);
        rt.invalidate();
        let request = rt
            .state
            .pending
            .detail
            .ok_or_else(|| format!("missing detail request for {route:?}"))?;
        rt.state.apply_event(Event::Error {
            request_id: Some(request),
            error: CoreError::NotFound("gone".to_owned()),
        });
        rt.invalidate();
        let expected = rt.state.locale().t(key).to_string();
        assert_eq!(rt.state.route, fallback);
        assert!(
            matches!(&rt.state.banner, Some(Banner::Error(text)) if *text == expected),
            "missing detail must show {key}: {:?}",
            rt.state.banner
        );
        assert!(matches!(rt.state.library.detail, Detail::None));
    }

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
