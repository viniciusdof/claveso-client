use std::time::Duration;

use claveso_core::protocol::Id;
use claveso_core::testing::FakeServer;
use claveso_core::{CoreError, Event, RequestId};

use super::{fixtures, signed_in_state, wait_until};
use crate::screens::Action;
use crate::state::{Banner, Detail, Modal, Route};

fn path_string(path: &std::path::Path) -> Result<String, CoreError> {
    path.to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| CoreError::Storage("path is not UTF-8".to_owned()))
}

#[test]
fn playlist_import_handles_bounded_files_and_errors() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;

    state.navigate(Route::Playlists);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        !s.library.playlists.is_empty()
    });
    let view = crate::screens::view(&state);
    assert!(
        view.rows
            .iter()
            .any(|row| matches!(row.action, Action::Modal(Modal::ImportPlaylist)))
    );
    let import_path = root.join("import.m3u");
    let content = "#EXTM3U\n#EXTINF:1,Artist - Title\nsong.flac\n";
    std::fs::write(&import_path, content).map_err(|err| CoreError::Storage(err.to_string()))?;
    state.open_modal(Modal::ImportPlaylist);
    let overlay = crate::overlays::view(&state)
        .ok_or_else(|| CoreError::Storage("import overlay missing".to_owned()))?;
    assert!(overlay.title.contains("Import"));
    state.submit_import_path(&path_string(&import_path)?);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.modal.is_none()
            && s.library
                .playlists
                .iter()
                .any(|playlist| playlist.name == "Imported playlist")
    });
    assert!(server.playlist_imports.lock().is_ok_and(|imports| {
        imports
            .iter()
            .any(|(name, body)| name.is_none() && body == content)
    }));

    let too_large = root.join("large.m3u");
    std::fs::write(
        &too_large,
        vec![b'a'; claveso_core::protocol::limits::MAX_M3U_BYTES + 1],
    )
    .map_err(|err| CoreError::Storage(err.to_string()))?;
    let imports_before = server
        .playlist_imports
        .lock()
        .map_or_else(|_| usize::MAX, |imports| imports.len());
    state.open_modal(Modal::ImportPlaylist);
    state.submit_import_path(&path_string(&too_large)?);
    let expected = state.locale().t("common.import_too_large").to_string();
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected),
    );
    assert_eq!(
        server
            .playlist_imports
            .lock()
            .map_or_else(|_| usize::MAX, |imports| imports.len()),
        imports_before
    );

    let invalid = root.join("invalid.m3u");
    std::fs::write(&invalid, [0xff_u8, 0xfe]).map_err(|err| CoreError::Storage(err.to_string()))?;
    let expected = state.locale().t("common.import_not_utf8").to_string();
    state.submit_import_path(&path_string(&invalid)?);
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected),
    );
    let missing = root.join("missing.m3u");
    let expected = state.locale().t("common.import_unreadable").to_string();
    state.submit_import_path(&path_string(&missing)?);
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected),
    );
    state.submit_import_path("");
    let expected = state
        .locale()
        .t("common.playlist_path_required")
        .to_string();
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected),
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn playlist_export_writes_files_and_reports_errors() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let exported_text = "#EXTM3U\n#PLAYLIST:Exported\n";
    server.set_playlist_export_text(exported_text);
    let (mut state, core, root) = signed_in_state(&server)?;
    state.navigate(Route::PlaylistDetail(Id::from(300)));
    wait_until(&mut state, Duration::from_secs(3), |s| {
        matches!(&s.library.detail, Detail::Playlist(detail)
            if detail.playlist.id == Id::from(300))
    });
    let view = crate::screens::view(&state);
    assert!(view.rows.iter().any(|row| matches!(
        row.action,
        Action::Modal(Modal::ExportPlaylist(id)) if id == Id::from(300)
    )));
    let export_path = root.join("export.m3u8");
    state.open_modal(Modal::ExportPlaylist(Id::from(300)));
    let overlay = crate::overlays::view(&state)
        .ok_or_else(|| CoreError::Storage("export overlay missing".to_owned()))?;
    assert!(overlay.title.contains("Export"));
    state.submit_export_path(Id::from(300), &path_string(&export_path)?);
    let expected = state
        .locale()
        .t("common.playlist_exported")
        .arg("path", export_path.display().to_string())
        .to_string();
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.banner, Some((Banner::Info(text), _)) if *text == expected),
    );
    assert_eq!(
        std::fs::read_to_string(&export_path).map_err(|err| CoreError::Storage(err.to_string()))?,
        exported_text
    );
    assert!(
        server
            .playlist_exports
            .lock()
            .is_ok_and(|ids| ids.contains(&Id::from(300)))
    );

    let unwritable = root.join("no-such-dir").join("export.m3u8");
    state.open_modal(Modal::ExportPlaylist(Id::from(300)));
    state.submit_export_path(Id::from(300), &path_string(&unwritable)?);
    let expected = state
        .locale()
        .t("common.playlist_export_failed")
        .arg("path", unwritable.display().to_string())
        .to_string();
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected),
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn overlapping_playlist_exports_keep_the_newest_target() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    let first = root.join("first.m3u8");
    let second = root.join("second.m3u8");
    state.export_target = Some((RequestId(2), Id::from(300), second.clone()));
    state.apply_event(Event::PlaylistExported {
        request_id: RequestId(1),
        id: Id::from(300),
        content: "stale".to_owned(),
    });
    assert!(!first.exists());
    state.apply_event(Event::PlaylistExported {
        request_id: RequestId(2),
        id: Id::from(300),
        content: "#EXTM3U\nnewest\n".to_owned(),
    });
    assert_eq!(
        std::fs::read_to_string(&second).map_err(|err| CoreError::Storage(err.to_string()))?,
        "#EXTM3U\nnewest\n"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
