use super::{signed_in_app, tap, wait_state};
use crate::state::{Modal, Route};

#[test]
fn genre_modal_selects_a_fixture_genre_and_resets_cursors() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    rt.state.navigate(Route::Albums);
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| s.route == Route::Albums
            && !s.library.albums.is_empty()),
        "expected the albums list"
    );

    tap(&mut rt, "albums-genre")?;
    assert_eq!(rt.state.modal, Some(Modal::Genres));
    assert!(
        wait_state(&mut rt, |s| s.library.genres.len() == 2),
        "expected the fixture genres"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("genres-modal").is_some(), "genre modal must open");
    assert!(rt.find("genre-item-0").is_some());
    assert_eq!(
        rt.state.library.genres,
        ["Electronic".to_owned(), "Synth-Pop".to_owned()]
    );

    tap(&mut rt, "genre-item-0")?;
    assert_eq!(rt.state.modal, None);
    assert_eq!(rt.state.library.filter.genre.as_deref(), Some("Electronic"));
    assert!(
        rt.state.library.albums.is_empty(),
        "albums reload from zero"
    );
    assert!(
        rt.state.library.tracks.is_empty(),
        "tracks reload from zero"
    );
    assert_eq!(rt.state.library.albums_cursor, 0);
    assert_eq!(rt.state.library.tracks_cursor, 0);
    assert!(
        wait_state(&mut rt, |s| !s.library.albums.is_empty()
            && !s.library.tracks.is_empty()),
        "expected the genre to reload albums and tracks from zero"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
