use std::time::Duration;

use claveso_core::testing::FakeServer;
use claveso_core::{CoreError, tracks_query};

use super::{fixtures, signed_in_state, wait_until};
use crate::input::{KEYMAP, KeyAction, TERMINAL_KEYMAP};
use crate::state::{Modal, Route};

#[test]
fn number_keys_and_genre_key_are_bound_and_labelled() {
    assert!(
        KEYMAP
            .iter()
            .any(|b| b.keys.contains(&"7") && b.action == KeyAction::Go(Route::Tracks))
    );
    assert!(
        KEYMAP
            .iter()
            .any(|b| b.keys.contains(&"8") && b.action == KeyAction::Go(Route::Favorites))
    );
    assert!(
        TERMINAL_KEYMAP
            .iter()
            .any(|b| b.keys.contains(&"g") && b.action == KeyAction::Genres)
    );
    assert_eq!(
        KeyAction::Go(Route::Tracks).label(claveso_core::i18n::Locale::En),
        "Go to Tracks"
    );
    assert_eq!(
        KeyAction::Go(Route::Favorites).label(claveso_core::i18n::Locale::En),
        "Go to Favorites"
    );
    assert_eq!(
        KeyAction::Genres.label(claveso_core::i18n::Locale::En),
        "Pick a genre"
    );
}

#[test]
fn tracks_route_appends_pages_and_follows_the_filter() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    server.set_page_size(2);
    let (mut state, core, root) = signed_in_state(&server)?;

    state.navigate(Route::Tracks);
    wait_until(&mut state, Duration::from_secs(5), |s| {
        s.library.tracks_total == 3 && s.library.tracks.len() == 2
    });
    let view = crate::screens::view(&state);
    let more = view.rows.last().expect("load more row");
    assert_eq!(more.label, "Load more…");
    state.selected = state.library.tracks.len() - 1;
    state.maybe_load_more_tracks();
    wait_until(&mut state, Duration::from_secs(5), |s| {
        s.library.tracks_cursor == 3
    });
    assert_eq!(state.library.tracks.len(), 3);
    let titles: Vec<&str> = state
        .library
        .tracks
        .iter()
        .map(|track| track.title.as_str())
        .collect();
    assert_eq!(titles, ["Around the World", "Get Lucky", "Instant Crush"]);

    let view = crate::screens::view(&state);
    assert_eq!(view.title, "Tracks");
    assert!(view.subtitle.contains("3 tracks"), "{}", view.subtitle);
    assert!(
        view.rows
            .iter()
            .any(|row| row.desc.contains("Daft Punk · Homework")),
        "rows must carry artist, album, and duration"
    );

    state.apply_genre(Some("Electronic".to_owned()));
    assert_eq!(state.library.filter.genre.as_deref(), Some("Electronic"));
    assert_eq!(state.library.tracks.len(), 0);
    assert_eq!(state.library.tracks_cursor, 0);
    assert_eq!(
        tracks_query(&state.library.filter, None).genre.as_deref(),
        Some("Electronic")
    );

    wait_until(&mut state, Duration::from_secs(5), |s| {
        s.library.tracks_total == 2 && s.library.tracks_cursor == 2
    });
    assert_eq!(state.library.tracks.len(), 2);
    assert!(
        state
            .library
            .tracks
            .iter()
            .all(|track| track.genres.iter().any(|genre| genre == "Electronic"))
    );
    let view = crate::screens::view(&state);
    assert!(
        view.subtitle.contains("genre:Electronic"),
        "the chosen genre must show in the filter note: {}",
        view.subtitle
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn genre_picker_lists_fixture_genres_and_resets_lists_on_choice() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;

    state.navigate(Route::Albums);
    wait_until(&mut state, Duration::from_secs(5), |s| {
        !s.library.albums.is_empty()
    });

    state.open_genres();
    assert_eq!(state.modal, Some(Modal::Genres));
    wait_until(&mut state, Duration::from_secs(5), |s| {
        !s.library.genres.is_empty()
    });
    assert_eq!(state.library.genres, ["Electronic", "House"]);

    let Some(overlay) = crate::overlays::view(&state) else {
        panic!("genre picker overlay must be open");
    };
    let options: Vec<&str> = overlay
        .rows()
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(options, ["All genres", "Electronic", "House"]);
    assert_eq!(
        overlay.rows()[1].action,
        crate::screens::Action::SelectGenre(Some("Electronic".to_owned()))
    );
    assert_eq!(
        overlay.rows()[0].action,
        crate::screens::Action::SelectGenre(None)
    );

    state.library.albums_total = 9;
    state.library.albums_cursor = 9;
    state.library.tracks_total = 4;
    state.library.tracks_cursor = 4;
    state.apply_genre(Some("House".to_owned()));

    assert_eq!(state.library.filter.genre.as_deref(), Some("House"));
    assert_eq!(state.modal, None);
    assert!(
        state.library.albums.is_empty()
            && state.library.artists.is_empty()
            && state.library.tracks.is_empty()
    );
    assert_eq!(
        (
            state.library.albums_total,
            state.library.albums_cursor,
            state.library.tracks_total,
            state.library.tracks_cursor
        ),
        (0, 0, 0, 0)
    );
    let albums = crate::screens::view(&state);
    assert!(
        albums.subtitle.contains("genre:House"),
        "{}",
        albums.subtitle
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
