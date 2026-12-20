use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod autoplay;
mod favorites;
mod filters;
mod flow;
mod jam;
mod m3u;
mod related;
mod requests;
mod settings;
mod smart;
mod snapshot;
mod synced;
mod tracks;
mod waveform;

use claveso_core::protocol::SessionCommand;
use claveso_core::testing::{FakeServer, album, artist_ref, track};
use claveso_core::{CoreError, CoreHandle};
use opentui::testing::TestApp;

use crate::app;
use crate::fixtures::{fixtures, start_fake_core};
use crate::screens::Action;
use crate::state::{AppState, Route, SignInForm};
use crate::theme::ThemeVariant;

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

fn mount_test_tui(
    remote_mode: bool,
) -> Result<(TestApp, CoreHandle, Arc<FakeServer>, PathBuf), CoreError> {
    mount_test_tui_with(FakeServer::new(fixtures()), remote_mode)
}

fn mount_test_tui_with(
    server: Arc<FakeServer>,
    remote_mode: bool,
) -> Result<(TestApp, CoreHandle, Arc<FakeServer>, PathBuf), CoreError> {
    let app = TestApp::new(120, 36);
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let (core, root) = start_fake_core(&server, remote_mode, wakeup)?;
    let _tui = app::mount(&app, core.clone(), pending, remote_mode, ThemeVariant::Dark);
    Ok((app, core, server, root))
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
fn back_navigation_tabs_context_keys_and_rejections_work() -> Result<(), CoreError> {
    let (app, core, _server, root) = mount_test_tui(false)?;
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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn selection_resets_when_entering_a_route() -> Result<(), CoreError> {
    let (app, core, _server, root) = mount_test_tui(false)?;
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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn core_wakeups_keep_focus_on_the_active_sign_in_field() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
    let _ = sign_in(&app);

    app.press("shift+p");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Add / Sign In")
    });
    for _ in 0..4 {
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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

fn core_only(core: &CoreHandle) -> crate::state::AppState {
    crate::state::AppState::new(core.clone(), false, ThemeVariant::Dark)
}

fn wait_until(state: &mut AppState, timeout: Duration, mut done: impl FnMut(&AppState) -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if done(state) {
            return;
        }
        state.poll_core();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(done(state), "state did not settle within {timeout:?}");
}

fn signed_in_state(server: &Arc<FakeServer>) -> Result<(AppState, CoreHandle, PathBuf), CoreError> {
    let (core, root) = start_fake_core(server, false, Arc::new(|| {}))?;
    let mut state = core_only(&core);
    let accepted = state.submit_sign_in(SignInForm {
        url: "http://127.0.0.1:3000".to_owned(),
        user: "vinicius".to_owned(),
        pass: "secret".to_owned(),
        label: String::new(),
    });
    assert!(accepted, "sign-in form must be accepted");
    wait_until(&mut state, Duration::from_secs(5), |s| {
        s.bootstrapped_profile.is_some()
    });
    Ok((state, core, root))
}

#[test]
fn screens_are_pure_over_snapshots_and_reject_non_track_rows() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (core, root) = start_fake_core(&server, false, Arc::new(|| {}))?;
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
    assert!(
        settings
            .rows
            .iter()
            .any(|r| r.label.contains("Client: claveso-tui"))
    );
    assert!(settings.rows.iter().any(|r| r.label.contains("Preamp")));

    state.navigate(Route::Playlists);
    let playlists = crate::screens::view(&state);
    assert!(
        playlists.intro.is_some(),
        "empty playlists show a placeholder"
    );

    let song = crate::screens::song::lyrics_rows(claveso_core::i18n::Locale::En, None, Some(0));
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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn library_lists_follow_the_server_total_across_pages() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
    server.set_page_size(1);
    sign_in(&app);
    let home = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Homework"));
    assert!(
        home.contains("Discovery") && home.contains("Homework"),
        "expected the second album page to load on its own:\n{home}"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
