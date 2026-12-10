use std::sync::Arc;
use std::time::{Duration, Instant};

use claveso_core::protocol::{Id, SessionCommand};
use claveso_core::testing::FakeServer;
use claveso_core::{CoreError, CoreHandle};
use rune::{ChromeInsets, Env, Runtime, TextEdit};

use crate::fixtures::{fixtures, start_fake_core};
use crate::shell;
use crate::state::{AppState, COVER_LARGE, COVER_THUMB, Detail, Modal, Popover, Route};
use crate::theme::ThemeVariant;

fn mount_headless_app() -> Result<(Runtime<AppState>, CoreHandle, Arc<FakeServer>), CoreError> {
    let server = FakeServer::new(fixtures());
    let core = start_fake_core(&server)?;
    let mut state = AppState::default();
    state.attach_image_cache(Arc::new(|| {}));
    state.attach_core(core.clone());
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(state, shell::view, (1440.0, 900.0), env);
    rt.frame(0.0);
    Ok((rt, core, server))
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

type SignedInApp = (Runtime<AppState>, CoreHandle, Arc<FakeServer>);

fn signed_in_app() -> Result<SignedInApp, String> {
    let (mut rt, core, server) = mount_headless_app().map_err(|e| e.to_string())?;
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
                && s.covers.image(Id::from(55), COVER_THUMB).is_some()
        }),
        "expected Home to bootstrap albums, playlists, and decoded album cover after sign-in"
    );
    Ok((rt, core, server))
}

fn open_album(rt: &mut Runtime<AppState>) -> Result<(), String> {
    tap(rt, "home-album-55")?;
    assert_eq!(rt.state.route, Route::AlbumDetail(Id::from(55)));
    assert!(
        wait_state(rt, |s| {
            matches!(s.library.detail, Detail::Album(_)) && s.covers.has(Id::from(55), COVER_LARGE)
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
    let (mut rt, core, server) = signed_in_app()?;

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
    assert!(rt.find("profile-signout-btn").is_some());

    tap(&mut rt, "profile-theme-btn")?;
    assert_eq!(rt.state.theme.variant, ThemeVariant::Light);

    tap(&mut rt, "profile-settings-btn")?;
    assert_eq!(rt.state.popover, None);
    assert_eq!(rt.state.route, Route::Settings);
    assert!(rt.find("settings-audio-card").is_some());
    assert!(rt.find("settings-appearance-card").is_some());
    assert!(rt.find("settings-connect-card").is_some());

    core.shutdown();
    Ok(())
}

#[test]
fn album_filter_add_to_playlist_and_player_links() -> Result<(), String> {
    let (mut rt, core, _server) = signed_in_app()?;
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
    let (mut rt, core, _server) = signed_in_app()?;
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
    Ok(())
}

#[test]
fn slider_drag_seeks_once_on_release_and_playlist_can_be_renamed_and_deleted() -> Result<(), String>
{
    let (mut rt, core, server) = signed_in_app()?;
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
    Ok(())
}

#[test]
fn global_shortcuts_match_the_tui_keymap() -> Result<(), String> {
    let (mut rt, core, server) = signed_in_app()?;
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
    Ok(())
}

#[test]
fn windows_caption_insets_clear_profile_button() -> Result<(), String> {
    let (mut rt, core, _server) = signed_in_app()?;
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
    Ok(())
}
