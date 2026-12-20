use std::time::Duration;

use claveso_core::CoreError;
use claveso_core::protocol::Id;
use claveso_core::testing::{FakeServer, playlist};

use super::{
    capture_text, fixtures, mount_test_tui_with, sign_in, signed_in_state, wait_frame, wait_until,
};
use crate::screens::Action;
use crate::state::{Banner, Detail, Modal, Route, SmartAction};

fn synced_fixtures() -> claveso_core::testing::Fixtures {
    let mut base = fixtures();
    let tracks = base.album_details[0].tracks.clone();
    let mut synced = playlist(310, "Library Mix", &tracks[..1]);
    synced.playlist.library_id = Some(Id::from(1));
    synced.playlist.source_path = Some("mix.m3u".to_owned());
    base.playlists.push(synced);
    base
}

#[test]
fn synced_playlist_is_read_only_and_hidden_from_add_to_playlist() -> Result<(), CoreError> {
    let server = FakeServer::new(synced_fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.library.playlists.len() >= 2
    });

    state.navigate(Route::PlaylistDetail(Id::from(310)));
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.library.detail, Detail::Playlist(detail) if detail.playlist.id == Id::from(310)),
    );
    let view = crate::screens::playlist::view(&state, Id::from(310));
    assert!(view.subtitle.contains("Read only"), "{}", view.subtitle);
    assert!(view.subtitle.contains("mix.m3u"), "{}", view.subtitle);
    assert!(
        view.rows.iter().all(|row| row.entry.is_none()),
        "read-only rows must not expose move or remove controls"
    );
    assert!(view.rows.iter().all(|row| !matches!(
        row.action,
        Action::RenamePlaylist(_)
            | Action::Modal(Modal::ConfirmDeletePlaylist(_))
            | Action::Smart(SmartAction::Edit(_))
    )));
    assert!(
        view.rows
            .iter()
            .any(|row| matches!(row.action, Action::Commands(_)))
    );
    assert!(view.rows.iter().any(|row| matches!(
        row.action,
        Action::Modal(Modal::ExportPlaylist(id)) if id == Id::from(310)
    )));

    state.start_add_to_playlist(vec![Id::from(101)]);
    let overlay = crate::overlays::view(&state)
        .ok_or_else(|| CoreError::Storage("add-to-playlist overlay missing".to_owned()))?;
    assert!(overlay.rows().iter().any(|row| row.label == "Favorites"));
    assert!(
        overlay.rows().iter().all(|row| row.label != "Library Mix"),
        "synced playlist must not be an add destination"
    );

    let Detail::Playlist(detail) = &state.library.detail else {
        return Err(CoreError::Storage("playlist detail missing".to_owned()));
    };
    let mut updated = detail.clone();
    updated.playlist.name = "Library Mix 2".to_owned();
    server.replace_playlist(*updated);
    state.navigate(Route::Playlists);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.library
            .playlists
            .iter()
            .any(|playlist| playlist.name == "Library Mix 2")
    });

    server.remove_playlist(Id::from(310));
    state.navigate(Route::PlaylistDetail(Id::from(310)));
    let expected = state.locale().t("common.playlist_missing").to_string();
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.route == Route::Playlists
            && matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected)
    });
    assert!(matches!(state.library.detail, Detail::None));

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn synced_playlist_shortcuts_are_ignored_from_list_and_detail() -> Result<(), CoreError> {
    let (app, core, _server, root) =
        mount_test_tui_with(FakeServer::new(synced_fixtures()), false)?;
    let _ = sign_in(&app);
    app.press("4");
    let list = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Library Mix"));
    assert!(list.contains("Library Mix"), "expected synced row:\n{list}");

    app.press("j");
    app.press("r");
    app.advance(Duration::from_millis(50));
    let after_rename = capture_text(&app);
    assert!(
        !after_rename.contains("Rename Playlist"),
        "r must not rename a synced playlist:\n{after_rename}"
    );
    app.press("d");
    app.advance(Duration::from_millis(50));
    let after_delete = capture_text(&app);
    assert!(
        !after_delete.contains("Delete Playlist"),
        "d must not delete a synced playlist:\n{after_delete}"
    );

    app.press("enter");
    let detail = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Read only"));
    assert!(detail.contains("Read only"), "expected detail:\n{detail}");
    for key in ["r", "d"] {
        app.press(key);
        app.advance(Duration::from_millis(50));
        let screen = capture_text(&app);
        assert!(
            !screen.contains("Rename Playlist") && !screen.contains("Delete Playlist"),
            "{key} must not edit a synced playlist detail:\n{screen}"
        );
    }

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
