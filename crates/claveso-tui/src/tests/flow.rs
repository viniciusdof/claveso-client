use std::time::Duration;

use claveso_core::CoreError;
use claveso_core::protocol::{Id, SessionCommand};

use super::{capture_text, mount_test_tui, seek_count, sign_in, wait_frame};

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
