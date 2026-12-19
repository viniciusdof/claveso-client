use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod favorites;
mod filters;
mod tracks;

use claveso_core::protocol::{Id, SessionCommand};
use claveso_core::testing::{FakeServer, album, artist_ref, temp_root, track};
use claveso_core::{
    ClientFlavor, Core, CoreConfig, CoreError, CoreHandle, InMemorySecretStore, PlatformAdapters,
};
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
    let app = TestApp::new(120, 36);
    let server = FakeServer::new(fixtures());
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
fn signed_out_login_browse_play_lyrics_queue_and_devices_flow() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;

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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn search_playlists_crud_help_and_remote_mode_work() -> Result<(), CoreError> {
    let (app, core, _server, root) = mount_test_tui(true)?;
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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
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
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn seek_keys_compound_and_progress_scrub_seeks_once() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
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
fn persisted_theme_is_applied_and_saved_on_toggle() -> Result<(), CoreError> {
    let root = temp_root("tui-theme");
    let settings_path = root.join("config.toml");
    std::fs::create_dir_all(&root).map_err(|err| CoreError::Storage(err.to_string()))?;
    std::fs::write(&settings_path, "[ui]\ntheme = \"light\"\n")
        .map_err(|err| CoreError::Storage(err.to_string()))?;

    let app = TestApp::new(120, 36);
    let server = FakeServer::new(fixtures());
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let adapters = PlatformAdapters::builder(Arc::new(InMemorySecretStore::default()))
        .gateway_factory(server.factory())
        .on_wake(wakeup)
        .build();
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .settings_file(&settings_path)
        .build()?;
    let core = Core::start_in_memory(config, adapters)?;
    let theme = core.snapshot().ui.theme;
    assert_eq!(theme, ThemeVariant::Light);

    let tui = crate::app::mount(&app, core.clone(), pending, false, theme);
    assert_eq!(tui.state.borrow().theme, ThemeVariant::Light);
    app.press("escape");
    app.press("t");
    let deadline = Instant::now() + Duration::from_secs(3);
    while tui.state.borrow().theme != ThemeVariant::Dark && Instant::now() < deadline {
        app.advance(Duration::from_millis(10));
    }
    assert_eq!(tui.state.borrow().theme, ThemeVariant::Dark);

    core.shutdown();
    let body = std::fs::read_to_string(&settings_path)
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("theme = \"dark\""), "{body}");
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

fn waveform_glyph(glyph: &str) -> bool {
    glyph
        .chars()
        .next()
        .is_some_and(|c| ('\u{2581}'..='\u{2588}').contains(&c))
}

fn waveform_width(frame: &str) -> usize {
    frame
        .lines()
        .map(|line| {
            line.chars()
                .filter(|c| ('\u{2581}'..='\u{2588}').contains(c))
                .count()
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn waveform_renders_for_the_played_track_and_scrubs_with_the_mouse() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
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
    assert!(
        core.snapshot().now_playing.waveform.is_some(),
        "expected the waveform for the current track in the snapshot"
    );
    let frame = wait_frame(&app, Duration::from_secs(3), |s| waveform_width(s) >= 20);
    assert!(
        waveform_width(&frame) >= 20,
        "expected the waveform to fill the seek bar:\n{frame}"
    );

    let cap = app.render();
    let mut bounds: Option<(u32, u32, u32)> = None;
    for y in 0..cap.height {
        for x in 0..cap.width {
            let Some(cell) = cap.cell(x, y) else {
                continue;
            };
            if waveform_glyph(&cell.symbol) {
                bounds = Some(match bounds {
                    None => (y, x, x),
                    Some((row, left, right)) if row == y => (row, left.min(x), right.max(x)),
                    Some(existing) => existing,
                });
            }
        }
    }
    let Some((row, left, right)) = bounds else {
        panic!("expected waveform blocks in the player bar");
    };
    assert!(
        right - left >= 20,
        "expected a full-width waveform, got columns {left}..={right}"
    );
    let to_u16 =
        |value: u32| u16::try_from(value).map_err(|err| CoreError::Storage(err.to_string()));
    let from = (to_u16(left + (right - left) / 4)?, to_u16(row)?);
    let to = (to_u16(left + 3 * (right - left) / 4)?, to_u16(row)?);

    let before = seek_count(&server);
    app.drag(from, to);
    let _ = wait_frame(&app, Duration::from_secs(3), |_| {
        seek_count(&server) > before
    });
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
        (150_000..=200_000).contains(&last),
        "expected a seek around 75% of the track, got {last}"
    );

    let _ = core.dispatch(claveso_core::Command::SetWaveform { enabled: false });
    let frame = wait_frame(&app, Duration::from_secs(3), |s| waveform_width(s) < 20);
    assert!(
        waveform_width(&frame) < 20,
        "disabling the waveform should show the plain slider:\n{frame}"
    );
    let _ = core.dispatch(claveso_core::Command::SetWaveform { enabled: true });
    let frame = wait_frame(&app, Duration::from_secs(3), |s| waveform_width(s) >= 20);
    assert!(
        waveform_width(&frame) >= 20,
        "enabling the waveform should draw it again:\n{frame}"
    );

    let _ = core.dispatch(claveso_core::Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 1,
    });
    let frame = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Instant Crush  ·") && waveform_width(s) < 20
    });
    assert!(
        waveform_width(&frame) < 20,
        "expected the plain slider when the track has no waveform:\n{frame}"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn language_rows_switch_the_settings_labels() -> Result<(), CoreError> {
    let app = TestApp::new(120, 36);
    let server = FakeServer::new(fixtures());
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let (core, root) = start_fake_core(&server, false, wakeup)?;
    let tui = crate::app::mount(&app, core.clone(), pending, false, ThemeVariant::Dark);
    let labels = || -> Vec<String> {
        crate::screens::settings::view(&tui.state.borrow())
            .rows
            .into_iter()
            .map(|row| row.label)
            .collect()
    };
    let has = |labels: &[String], text: &str| labels.iter().any(|label| label.contains(text));

    let english = labels();
    assert!(has(&english, "● Language: System (English)"), "{english:?}");
    assert!(
        has(&english, "○ Language: Português (Brasil)"),
        "{english:?}"
    );

    let _ = core.dispatch(claveso_core::Command::SetLocale {
        locale: Some(claveso_core::i18n::Locale::PtBr),
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while !has(&labels(), "● Idioma: Português (Brasil)") && Instant::now() < deadline {
        app.advance(Duration::from_millis(10));
    }
    let portuguese = labels();
    assert!(
        has(&portuguese, "● Idioma: Português (Brasil)"),
        "{portuguese:?}"
    );
    assert!(
        has(&portuguese, "○ Idioma: Sistema (English)"),
        "{portuguese:?}"
    );
    assert!(has(&portuguese, "● Qualidade: Original"), "{portuguese:?}");
    assert!(has(&portuguese, "ReplayGain: Desligado"), "{portuguese:?}");
    assert!(has(&portuguese, "● Waveform: Ligada"), "{portuguese:?}");
    assert!(has(&portuguese, "○ Waveform: Desligada"), "{portuguese:?}");
    assert!(
        has(
            &portuguese,
            "Fila de histórico offline: 0 escutas pendentes"
        ),
        "{portuguese:?}"
    );
    assert_eq!(
        crate::screens::settings::view(&tui.state.borrow()).title,
        "Configurações"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn devices_popover_lists_local_outputs_except_in_remote_mode_and_settings_lists_cache()
-> Result<(), CoreError> {
    for remote_mode in [false, true] {
        let app = TestApp::new(120, 36);
        let server = FakeServer::new(fixtures());
        let (wakeup, pending) = app::build_wakeup(app.proxy());
        let (core, root) = start_fake_core(&server, remote_mode, wakeup)?;
        let tui = crate::app::mount(&app, core.clone(), pending, remote_mode, ThemeVariant::Dark);
        sign_in(&app);
        app.press("escape");
        app.press("6");
        wait_frame(&app, Duration::from_secs(3), |s| {
            s.contains("Quality: Original")
        });

        let labels: Vec<String> = crate::screens::settings::view(&tui.state.borrow())
            .rows
            .into_iter()
            .map(|row| row.label)
            .collect();
        let has = |text: &str| labels.iter().any(|label| label.contains(text));
        assert!(has("Cache: 0.0 MB of 200.0 MB"), "{labels:?}");
        assert!(has("● Cache limit: 200 MB"), "{labels:?}");
        assert!(!has("Output"), "{labels:?}");

        app.press("shift+d");
        let frame = wait_frame(&app, Duration::from_secs(3), |s| {
            s.contains("Nothing playing")
        });
        assert!(frame.contains("Other devices"), "{frame}");
        assert!(frame.contains("Audio settings"), "{frame}");
        assert_eq!(
            frame.contains("This computer") && frame.contains("System default"),
            !remote_mode,
            "remote_mode={remote_mode}:\n{frame}"
        );
        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}
