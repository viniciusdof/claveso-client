use claveso_core::protocol::Id;
use claveso_core::testing::FakeServer;
use claveso_core::{CoreError, Event, RequestId};
use rune::TextEdit;

use super::related::mount_sized;
use super::{tap, wait_state};
use crate::fixtures::fixtures;
use crate::state::{Banner, Detail, Modal, Route};

fn path_text(path: &std::path::Path) -> Result<TextEdit, String> {
    path.to_str()
        .map(TextEdit::new)
        .ok_or_else(|| "path is not UTF-8".to_owned())
}

#[test]
fn playlist_import_uses_bounded_file_io() -> Result<(), String> {
    let server = FakeServer::new(fixtures());
    let (mut rt, core, server, root) = mount_sized(server, 1440.0, 900.0)?;

    rt.state.navigate(Route::Playlists);
    rt.invalidate();
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("playlists-import-btn").is_some());
    tap(&mut rt, "playlists-import-btn")?;
    assert_eq!(rt.state.modal, Some(Modal::ImportPlaylist));
    assert!(rt.find("playlist-path-modal").is_some());

    let import_path = root.join("import.m3u");
    let content = "#EXTM3U\n#EXTINF:1,Artist - Title\nsong.flac\n";
    std::fs::write(&import_path, content).map_err(|err| err.to_string())?;
    rt.state.playlist_path = path_text(&import_path)?;
    rt.invalidate();
    tap(&mut rt, "playlist-path-submit")?;
    assert!(
        wait_state(&mut rt, |s| {
            s.modal.is_none()
                && s.library
                    .playlists
                    .iter()
                    .any(|playlist| playlist.name == "Imported playlist")
        }),
        "import must refresh the playlist list"
    );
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
    .map_err(|err| err.to_string())?;
    let imports_before = server
        .playlist_imports
        .lock()
        .map_or_else(|_| usize::MAX, |imports| imports.len());
    tap(&mut rt, "playlists-import-btn")?;
    rt.state.playlist_path = path_text(&too_large)?;
    rt.invalidate();
    tap(&mut rt, "playlist-path-submit")?;
    assert!(wait_state(&mut rt, |s| {
        let expected = s.locale().t("common.import_too_large").to_string();
        matches!(&s.banner, Some(Banner::Error(text)) if *text == expected)
    }));
    assert_eq!(
        server
            .playlist_imports
            .lock()
            .map_or_else(|_| usize::MAX, |imports| imports.len()),
        imports_before
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn playlist_export_writes_files_and_reports_server_errors() -> Result<(), String> {
    let server = FakeServer::new(fixtures());
    let exported_text = "#EXTM3U\n#PLAYLIST:Exported\n";
    server.set_playlist_export_text(exported_text);
    let (mut rt, core, server, root) = mount_sized(server, 1440.0, 900.0)?;
    rt.state.navigate(Route::PlaylistDetail(Id::from(300)));
    rt.invalidate();
    assert!(wait_state(&mut rt, |s| matches!(
        &s.library.detail,
        Detail::Playlist(detail) if detail.playlist.id == Id::from(300)
    )));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("playlist-export-btn").is_some());
    tap(&mut rt, "playlist-export-btn")?;
    assert_eq!(rt.state.modal, Some(Modal::ExportPlaylist(Id::from(300))));
    let export_path = root.join("export.m3u8");
    rt.state.playlist_path = path_text(&export_path)?;
    rt.invalidate();
    tap(&mut rt, "playlist-path-submit")?;
    assert!(wait_state(&mut rt, |s| {
        let expected = s
            .locale()
            .t("common.playlist_exported")
            .arg("path", export_path.display().to_string())
            .to_string();
        matches!(&s.banner, Some(Banner::Info(text)) if *text == expected)
    }));
    assert_eq!(
        std::fs::read_to_string(&export_path).map_err(|err| err.to_string())?,
        exported_text
    );
    assert!(
        server
            .playlist_exports
            .lock()
            .is_ok_and(|ids| ids.contains(&Id::from(300)))
    );

    server.fail_playlist_export(Some(CoreError::NotFound("playlist".to_owned())));
    tap(&mut rt, "playlist-export-btn")?;
    rt.state.playlist_path = path_text(&export_path)?;
    rt.invalidate();
    tap(&mut rt, "playlist-path-submit")?;
    assert!(wait_state(&mut rt, |s| {
        let expected = s
            .locale()
            .t("error.not_found")
            .arg("detail", "playlist")
            .to_string();
        matches!(&s.banner, Some(Banner::Error(text)) if *text == expected)
    }));
    server.fail_playlist_export(None);

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn overlapping_playlist_exports_keep_the_newest_target() -> Result<(), String> {
    let server = FakeServer::new(fixtures());
    let (mut rt, core, _server, root) = mount_sized(server, 1440.0, 900.0)?;
    let second = root.join("second.m3u8");
    rt.state.export_target = Some((RequestId(2), Id::from(300), second.clone()));
    rt.state.apply_event(Event::PlaylistExported {
        request_id: RequestId(1),
        id: Id::from(300),
        content: "stale".to_owned(),
    });
    rt.state.apply_event(Event::PlaylistExported {
        request_id: RequestId(2),
        id: Id::from(300),
        content: "#EXTM3U\nnewest\n".to_owned(),
    });
    assert_eq!(
        std::fs::read_to_string(&second).map_err(|err| err.to_string())?,
        "#EXTM3U\nnewest\n"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
