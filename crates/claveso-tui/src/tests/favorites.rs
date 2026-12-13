use std::sync::Arc;
use std::time::Duration;

use claveso_core::protocol::{AlbumSort, Favorite, FavoriteKind, Id, Page};
use claveso_core::testing::{FakeServer, album, artist, artist_ref, track};
use claveso_core::{CoreError, Event, RequestId, album_query, artist_query};

use super::{
    core_only, fixtures, mount_test_tui, sign_in, signed_in_state, start_fake_core, wait_frame,
    wait_until,
};
use crate::state::{AppState, Route};

fn load_more_favorites(state: &mut AppState) {
    let view = crate::screens::favorites::view(state);
    let more = view.rows.last().expect("load more row");
    assert_eq!(more.label, "Load more…");
    if let crate::screens::Action::Commands(commands) = &more.action {
        for command in commands {
            state.dispatch(command.clone());
        }
    }
}

fn favorite_writes(server: &FakeServer) -> Vec<(FavoriteKind, Id, bool)> {
    server
        .favorite_writes
        .lock()
        .map_or_else(|_| Vec::new(), |writes| writes.clone())
}

#[test]
fn favorite_key_toggles_the_highlighted_album_on_the_server() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
    let _ = sign_in(&app);
    app.press("2");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Homework"));

    app.press("s");
    let starred = wait_frame(&app, Duration::from_secs(3), |s| s.contains("★ Discovery"));
    assert!(
        starred.contains("★ Discovery"),
        "expected a starred row:\n{starred}"
    );
    assert_eq!(
        favorite_writes(&server),
        vec![(FavoriteKind::Album, Id::from(55), true)]
    );

    app.press("s");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| !s.contains("★ Discovery"));
    assert_eq!(
        favorite_writes(&server),
        vec![
            (FavoriteKind::Album, Id::from(55), true),
            (FavoriteKind::Album, Id::from(55), false),
        ]
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorite_changed_events_patch_lists_details_and_the_track_cache() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (core, root) = start_fake_core(&server, false, Arc::new(|| {}))?;
    let mut state = core_only(&core);
    let by = artist_ref(1, "Daft Punk");
    let mut disc = album(1, "Discovery", &by);
    disc.favorite = false;
    state.library.albums = vec![disc.clone()];
    state.library.artists = vec![artist(2, "Daft Punk")];
    state
        .library
        .track_cache
        .insert(Id::from(7), track(7, "Get Lucky", &disc));

    state.apply_event(Event::FavoriteChanged {
        request_id: RequestId(1),
        kind: FavoriteKind::Album,
        id: Id::from(1),
        favorite: true,
    });
    state.apply_event(Event::FavoriteChanged {
        request_id: RequestId(2),
        kind: FavoriteKind::Artist,
        id: Id::from(2),
        favorite: true,
    });
    state.apply_event(Event::FavoriteChanged {
        request_id: RequestId(3),
        kind: FavoriteKind::Track,
        id: Id::from(7),
        favorite: true,
    });

    assert_eq!(state.library.albums.first().map(|a| a.favorite), Some(true));
    assert_eq!(
        state.library.artists.first().map(|a| a.favorite),
        Some(true)
    );
    assert_eq!(
        state
            .library
            .track_cache
            .get(&Id::from(7))
            .map(|t| t.favorite),
        Some(true)
    );
    let rows = crate::screens::library::albums(&state);
    assert_eq!(
        rows.rows.first().map(|r| r.option().name),
        Some("★ Discovery".to_owned())
    );
    let rows = crate::screens::library::artists(&state);
    assert_eq!(
        rows.rows.first().map(|r| r.option().name),
        Some("★ Daft Punk".to_owned())
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorites_only_toggle_resets_lists_and_queries_page_zero() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (core, root) = start_fake_core(&server, false, Arc::new(|| {}))?;
    let mut state = core_only(&core);
    let by = artist_ref(1, "Daft Punk");
    state.library.albums = vec![album(1, "Discovery", &by)];
    state.library.albums_total = 5;
    state.library.albums_cursor = 1;
    state.library.artists = vec![artist(2, "Daft Punk")];
    state.library.artists_total = 4;
    state.library.artists_cursor = 1;

    state.toggle_favorites_only();

    assert!(state.library.filter.favorites_only);
    assert!(state.library.albums.is_empty() && state.library.artists.is_empty());
    assert_eq!(
        (state.library.albums_total, state.library.albums_cursor),
        (0, 0)
    );
    assert_eq!(
        (state.library.artists_total, state.library.artists_cursor),
        (0, 0)
    );
    let albums = album_query(&state.library.filter, None);
    assert_eq!(albums.favorite, Some(true));
    assert_eq!(albums.offset, None);
    let artists = artist_query(&state.library.filter, None);
    assert_eq!(artists.favorite, Some(true));
    assert_eq!(artists.offset, None);

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorites_route_pages_mixed_kinds_without_duplicates_and_clears_stars() -> Result<(), CoreError>
{
    let server = FakeServer::new(fixtures());
    server.set_page_size(1);
    let (mut state, core, root) = signed_in_state(&server)?;

    state.navigate(Route::Favorites);
    wait_until(&mut state, Duration::from_secs(5), |s| {
        s.library.favorites_total == 3 && s.library.favorites.len() == 1
    });
    for expected in 2..=3 {
        load_more_favorites(&mut state);
        wait_until(&mut state, Duration::from_secs(5), |s| {
            s.library.favorites.len() == expected
        });
    }
    assert_eq!(state.library.favorites.len(), 3);
    let kinds: Vec<&str> = state
        .library
        .favorites
        .iter()
        .map(|item| match item {
            Favorite::Track { .. } => "track",
            Favorite::Album { .. } => "album",
            Favorite::Artist { .. } => "artist",
        })
        .collect();
    assert_eq!(kinds, ["track", "album", "artist"]);
    assert!(state.library.track_cache.contains_key(&Id::from(101)));

    let view = crate::screens::favorites::view(&state);
    assert_eq!(view.title, "Favorites");
    assert!(view.subtitle.contains("3 favorites"), "{}", view.subtitle);
    assert!(
        view.rows
            .iter()
            .any(|row| row.option().name == "★ Get Lucky"),
        "the favorited track must render its star"
    );
    assert!(view.rows.iter().any(|row| row.label == "Discovery"
        && row.action == crate::screens::Action::Go(Route::AlbumDetail(Id::from(55)))));
    assert!(
        view.rows
            .iter()
            .any(|row| row.action == crate::screens::Action::Go(Route::ArtistDetail(Id::from(10))))
    );

    state.apply_event(Event::FavoriteChanged {
        request_id: RequestId(9),
        kind: FavoriteKind::Track,
        id: Id::from(101),
        favorite: false,
    });
    assert_eq!(state.library.favorites.len(), 3);
    let view = crate::screens::favorites::view(&state);
    let Some(row) = view.rows.iter().find(|row| row.label == "Get Lucky") else {
        panic!("an unfavorited row must stay visible");
    };
    assert_eq!(row.option().name, "Get Lucky");
    assert_eq!(
        row.favorite,
        Some(crate::screens::FavoriteTarget {
            kind: FavoriteKind::Track,
            id: Id::from(101),
            favorite: false,
        })
    );

    let duplicated = Favorite::Track {
        track: track(
            7,
            "Get Lucky",
            &album(1, "Discovery", &artist_ref(1, "Daft Punk")),
        ),
    };
    state.library.favorites.clear();
    state.library.favorites_total = 0;
    state.library.favorites_cursor = 0;
    for offset in 0_i64..2 {
        state.apply_event(Event::FavoritesLoaded {
            request_id: RequestId(offset.cast_unsigned()),
            page: Page {
                items: vec![duplicated.clone()],
                total: 2,
                offset,
                limit: 1,
            },
        });
    }
    assert_eq!(state.library.favorites.len(), 1);
    assert_eq!(
        (
            state.library.favorites_total,
            state.library.favorites_cursor
        ),
        (2, 2)
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn album_sort_cycles_without_random_and_feeds_the_query() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (core, root) = start_fake_core(&server, false, Arc::new(|| {}))?;
    let mut state = core_only(&core);
    assert_eq!(
        album_query(&state.library.filter, None).sort,
        Some(AlbumSort::Title)
    );
    let cycle = [
        AlbumSort::Artist,
        AlbumSort::ReleaseDate,
        AlbumSort::Added,
        AlbumSort::Title,
    ];
    for sort in cycle {
        state.cycle_album_sort();
        assert_eq!(album_query(&state.library.filter, None).sort, Some(sort));
        assert_ne!(sort, AlbumSort::Random);
    }

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
