use std::sync::Arc;
use std::time::{Duration, Instant};

use claveso_core::protocol::{
    Album, ArtistDetail, ConnectDevice, Id, SearchResults, SessionCommand, Track,
};
use claveso_core::testing::{
    FakeServer, Fixtures, album, album_detail, artist, artist_ref, device, playlist, synced_lyrics,
    track,
};
use claveso_core::{ClientFlavor, Core, CoreConfig, CoreError, CoreHandle, PlatformAdapters};
use opentui::testing::TestApp;

use crate::app;
use crate::screens::Action;
use crate::state::Route;
use crate::theme::ThemeVariant;

fn fixtures() -> Fixtures {
    let daft_punk = artist_ref(10, "Daft Punk");
    let discovery = Album {
        release_date: Some("2001".to_owned()),
        has_cover: false,
        ..album(55, "Discovery", &daft_punk)
    };
    let homework = Album {
        release_date: Some("1997".to_owned()),
        has_cover: false,
        ..album(56, "Homework", &daft_punk)
    };
    let get_lucky = Track {
        genres: vec!["Electronic".to_owned()],
        has_lyrics: true,
        ..track(101, "Get Lucky", &discovery)
    };
    let instant_crush = Track {
        genres: vec!["Electronic".to_owned()],
        track_number: Some(2),
        ..track(102, "Instant Crush", &discovery)
    };
    let around_the_world = Track {
        genres: vec!["House".to_owned()],
        duration_ms: 429_000,
        ..track(103, "Around the World", &homework)
    };
    let discovery = album_detail(discovery, vec![get_lucky.clone(), instant_crush]);
    let homework = album_detail(homework, vec![around_the_world]);
    Fixtures {
        username: "vinicius".to_owned(),
        devices: vec![
            device(77, "MacBook (TUI)", true),
            ConnectDevice {
                shared: true,
                ..device(88, "Living Room Speaker", true)
            },
        ],
        artists: vec![artist(10, "Daft Punk")],
        artist_details: vec![ArtistDetail {
            artist: artist(10, "Daft Punk"),
            albums: vec![discovery.album.clone()],
            bio: Some("French electronic duo.".to_owned()),
            url: None,
        }],
        albums: vec![discovery.album.clone(), homework.album.clone()],
        search: SearchResults {
            artists: Vec::new(),
            albums: vec![discovery.album.clone()],
            tracks: vec![get_lucky.clone()],
        },
        album_details: vec![discovery, homework],
        lyrics: [(
            Id::from(101),
            synced_lyrics(&[(0, "We're up all night"), (10_000, "To get lucky")]),
        )]
        .into(),
        cover: None,
        playlists: vec![playlist(300, "Favorites", &[get_lucky])],
        ..Fixtures::default()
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
    let server = FakeServer::new(fixtures());
    let root = std::env::temp_dir().join(format!(
        "claveso-tui-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .player_mode(!remote_mode)
        .build()?;
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let adapters = PlatformAdapters::builder()
        .gateway_factory(server.factory())
        .on_wake(wakeup)
        .build();
    let core = Core::start_in_memory(config, adapters)?;
    let _tui = app::mount(&app, core.clone(), pending, remote_mode, ThemeVariant::Dark);
    Ok((app, core, server))
}

fn sign_in(app: &TestApp) -> String {
    app.type_text("http://127.0.0.1:3000");
    app.press("tab");
    app.type_text("vinicius");
    app.press("tab");
    app.type_text("secret");
    app.press("enter");
    wait_frame(app, Duration::from_secs(3), |s| s.contains("Discovery"))
}

fn seek_count(server: &FakeServer) -> usize {
    server.connect_commands.lock().map_or(0, |g| {
        g.iter()
            .filter(|c| matches!(c, SessionCommand::Seek { .. }))
            .count()
    })
}

#[test]
fn signed_out_login_browse_play_lyrics_queue_and_devices_flow() -> Result<(), CoreError> {
    let (app, core, server) = mount_test_tui(false)?;

    let screen = capture_text(&app);
    assert!(
        screen.contains("Sign In to Claveso"),
        "expected login dialog on startup:\n{screen}"
    );
    let home = sign_in(&app);
    assert!(home.contains("Discovery"), "expected Home albums:\n{home}");

    app.press("j");
    app.press("enter");
    let album = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    assert!(
        album.contains("Get Lucky"),
        "expected album tracks:\n{album}"
    );

    for _ in 0..4 {
        app.press("j");
    }
    app.press("enter");
    let playing = wait_frame(&app, Duration::from_secs(3), |s| s.contains("[⏸ Pause]"));
    assert!(
        playing.contains("[⏸ Pause]") && playing.contains("Get Lucky"),
        "expected the player bar to show the active track:\n{playing}"
    );

    app.press("shift+l");
    let lyrics = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("We're up all night")
    });
    assert!(
        lyrics.contains("We're up all night"),
        "expected lyrics:\n{lyrics}"
    );
    app.press("escape");

    app.press("shift+q");
    let queue = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Queue"));
    assert!(
        queue.contains("Up Next in Queue"),
        "expected queue:\n{queue}"
    );
    app.press("escape");

    app.press("shift+d");
    let devices = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Living Room Speaker")
    });
    assert!(
        devices.contains("Living Room Speaker"),
        "expected devices:\n{devices}"
    );
    app.press("j");
    app.press("enter");
    assert!(
        wait_frame(&app, Duration::from_secs(2), |s| {
            server.received(&SessionCommand::TransferTo {
                device_id: Id::from(88),
            }) && !s.contains("Connect Devices")
        })
        .contains("Discovery"),
        "expected the transfer to land and the overlay to close"
    );

    core.shutdown();
    Ok(())
}

#[test]
fn search_playlists_crud_help_and_remote_mode_work() -> Result<(), CoreError> {
    let (app, core, _server) = mount_test_tui(true)?;
    let initial = capture_text(&app);
    assert!(
        initial.contains("REMOTE"),
        "expected REMOTE badge:\n{initial}"
    );
    let _ = sign_in(&app);

    app.press("/");
    app.type_text("Lucky");
    app.press("enter");
    let searched = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    assert!(
        searched.contains("Get Lucky"),
        "expected search results:\n{searched}"
    );

    app.press("4");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Favorites"));
    app.press("n");
    app.type_text("Roadtrip");
    app.press("enter");
    assert!(
        wait_frame(&app, Duration::from_secs(3), |s| s.contains("Roadtrip")).contains("Roadtrip")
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
    assert!(renamed.contains("Weekend"), "expected rename:\n{renamed}");

    app.press("d");
    let confirm = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Delete Playlist")
    });
    assert!(
        confirm.contains("Delete Playlist"),
        "expected confirmation:\n{confirm}"
    );
    app.press("escape");
    let kept = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Weekend"));
    assert!(
        kept.contains("Weekend"),
        "Esc must keep the playlist:\n{kept}"
    );
    app.press("d");
    app.press("enter");
    assert!(
        !wait_frame(&app, Duration::from_secs(3), |s| !s.contains("Weekend")).contains("Weekend")
    );

    app.press("6");
    let settings = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("terminal-dark")
    });
    assert!(
        settings.contains("ReplayGain"),
        "expected settings:\n{settings}"
    );
    app.press("t");
    let light = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("terminal-light")
    });
    assert!(
        light.contains("terminal-light"),
        "expected light theme:\n{light}"
    );

    app.press("?");
    let help = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Keyboard Shortcuts")
    });
    assert!(help.contains("Play / Pause"), "expected help:\n{help}");

    core.shutdown();
    Ok(())
}

#[test]
fn back_navigation_tabs_context_keys_and_rejections_work() -> Result<(), CoreError> {
    let (app, core, _server) = mount_test_tui(false)?;
    let _ = sign_in(&app);

    app.press("2");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Homework"));
    app.press("j");
    app.press("enter");
    assert!(
        wait_frame(&app, Duration::from_secs(3), |s| {
            s.contains("Around the World")
        })
        .contains("Around the World")
    );

    app.press("3");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Daft Punk"));
    app.press("enter");
    let overview = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("French electronic duo")
    });
    assert!(
        overview.contains("Overview"),
        "expected artist tabs:\n{overview}"
    );
    app.press("shift+tab");
    let about = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("terminal") || s.contains("French electronic duo.")
    });
    assert!(
        about.contains("French electronic duo."),
        "expected About tab:\n{about}"
    );

    app.press("backspace");
    app.press("backspace");
    let albums = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Discovery"));
    assert!(
        albums.contains("Homework"),
        "expected album list:\n{albums}"
    );

    app.press("2");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Discovery"));
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    for _ in 0..4 {
        app.press("j");
    }
    app.press("a");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Add to Playlist")
    });
    app.press("j");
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
        s.contains("Top Picks") && !s.contains("changed elsewhere")
    });
    assert!(renamed.contains("Top Picks"), "expected rename:\n{renamed}");

    core.shutdown();
    Ok(())
}

#[test]
fn selection_resets_when_entering_a_route() -> Result<(), CoreError> {
    let (app, core, _server) = mount_test_tui(false)?;
    let _ = sign_in(&app);

    app.press("j");
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    app.press("backspace");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Homework"));
    app.press("j");
    app.press("enter");
    let opened = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Around the World")
    });
    assert!(
        opened.contains("1 Around the World"),
        "the track list must start at the first row, not inherit the list selection:\n{opened}"
    );

    core.shutdown();
    Ok(())
}

#[test]
fn core_wakeups_keep_focus_on_the_active_sign_in_field() -> Result<(), CoreError> {
    let (app, core, server) = mount_test_tui(false)?;
    let _ = sign_in(&app);

    app.press("shift+p");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Add / Sign In")
    });
    for _ in 0..3 {
        app.press("j");
    }
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Sign In to Claveso")
    });
    app.press("tab");
    let _ = core.dispatch(claveso_core::Command::SetVolume { volume: 30 });
    let _ = wait_frame(&app, Duration::from_secs(2), |_| {
        server.received(&SessionCommand::SetVolume { volume: 30 })
    });
    let _ = wait_frame(&app, Duration::from_millis(200), |_| false);
    app.type_text("zz");
    let typed = wait_frame(&app, Duration::from_secs(2), |s| s.contains("viniciuszz"));
    assert!(
        typed.contains("viniciuszz") && !typed.contains("3000zz"),
        "typing must stay in the username field after a core wakeup:\n{typed}"
    );

    core.shutdown();
    Ok(())
}

#[test]
fn seek_keys_compound_and_progress_scrub_seeks_once() -> Result<(), CoreError> {
    let (app, core, server) = mount_test_tui(false)?;
    let _ = sign_in(&app);

    app.press("2");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Discovery"));
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    for _ in 0..4 {
        app.press("j");
    }
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("[⏸ Pause]"));

    app.press(".");
    app.press(".");
    assert!(
        wait_frame(&app, Duration::from_secs(3), |s| {
            seek_count(&server) == 2 && s.contains("[⏸ Pause]")
        })
        .contains("[⏸ Pause]")
    );
    let last = server.connect_commands.lock().map_or(0, |g| {
        g.iter()
            .rev()
            .find_map(|c| match c {
                SessionCommand::Seek { position_ms } => Some(*position_ms),
                _ => None,
            })
            .unwrap_or(0)
    });
    assert!(
        (20_000..=21_000).contains(&last),
        "expected ~20s, got {last}"
    );

    core.shutdown();
    Ok(())
}

fn core_only(core: &CoreHandle) -> crate::state::AppState {
    crate::state::AppState::new(core.clone(), false, ThemeVariant::Dark)
}

#[test]
fn screens_are_pure_over_snapshots_and_reject_non_track_rows() {
    let root = std::env::temp_dir().join(format!("claveso-tui-pure-{}", std::process::id()));
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("d"), root.join("c"))
        .build()
        .expect("config");
    let core = Core::start_in_memory(config, PlatformAdapters::default()).expect("core");
    let mut state = core_only(&core);

    let home = crate::screens::home::view(&state);
    assert_eq!(home.title, "Home");
    assert_eq!(home.tabs.map(|t| t.labels.len()), Some(4));

    let settings = crate::screens::settings::view(&state);
    assert!(
        settings
            .rows
            .iter()
            .any(|r| matches!(r.action, Action::Commands(_)))
    );

    state.navigate(Route::Playlists);
    let playlists = crate::screens::view(&state);
    assert!(
        playlists.intro.is_some(),
        "empty playlists show a placeholder"
    );

    let song = crate::screens::song::lyrics_rows(None, Some(0));
    assert!(song.0[0].label.contains("No lyrics"));

    let module = crate::screens::album::matches_filter;
    let disc = track(
        1,
        "Discovery",
        &album(9, "Discovery", &artist_ref(1, "Daft Punk")),
    );
    assert!(module(&disc, "discov"));
    assert!(!module(&disc, "homework"));

    core.shutdown();
}
