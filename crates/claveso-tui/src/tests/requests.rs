use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use claveso_core::protocol::{Id, Page, SearchResults};
use claveso_core::testing::{FakeServer, album, album_detail, artist_ref};
use claveso_core::{CoreError, Event, RequestId};

use super::{core_only, fixtures, signed_in_state, start_fake_core, wait_until};
use crate::state::{Detail, Modal, Route, SignInForm};

#[test]
fn late_album_and_search_replies_do_not_replace_the_current_view() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (core, root) = start_fake_core(&server, false, Arc::new(|| {}))?;
    let mut state = core_only(&core);
    let by = artist_ref(1, "Daft Punk");
    let first = album_detail(album(1, "Discovery", &by), Vec::new());
    let second = album_detail(album(2, "Homework", &by), Vec::new());

    state.navigate(Route::AlbumDetail(Id::from(2)));
    state.pending.detail = Some(RequestId(2));
    state.apply_event(Event::AlbumLoaded {
        request_id: RequestId(1),
        detail: Box::new(first),
    });
    assert!(
        matches!(state.library.detail, Detail::None),
        "a late album reply for another request must be dropped"
    );
    state.apply_event(Event::AlbumLoaded {
        request_id: RequestId(2),
        detail: Box::new(second),
    });
    match &state.library.detail {
        Detail::Album(detail) => assert_eq!(detail.album.id, Id::from(2)),
        _ => {
            return Err(CoreError::Storage(
                "expected the current album reply to apply".to_owned(),
            ));
        }
    }

    state.navigate(Route::Search);
    state.search_query = "jazz".to_owned();
    state.pending.search = Some(RequestId(4));
    let old = SearchResults {
        albums: vec![album(1, "Old Results", &by)],
        ..SearchResults::default()
    };
    state.apply_event(Event::SearchCompleted {
        request_id: RequestId(3),
        query: "old".to_owned(),
        results: Box::new(old),
    });
    assert!(
        state.library.search_results.is_none(),
        "a late search reply must not fill the search screen"
    );
    let current = SearchResults {
        albums: vec![album(2, "Current Results", &by)],
        ..SearchResults::default()
    };
    state.apply_event(Event::SearchCompleted {
        request_id: RequestId(4),
        query: "jazz".to_owned(),
        results: Box::new(current),
    });
    assert_eq!(
        state
            .library
            .search_results
            .as_ref()
            .and_then(|results| results.albums.first())
            .map(|album| album.title.as_str()),
        Some("Current Results")
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn add_profile_modal_stays_open_while_signed_in_and_closes_after_sign_in() -> Result<(), CoreError>
{
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;

    state.open_modal(Modal::SignIn);
    let _ = core.dispatch(claveso_core::Command::SetVolume { volume: 40 });
    for _ in 0..20 {
        state.poll_core();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        state.modal,
        Some(Modal::SignIn),
        "the add-profile dialog must survive wakeups while signed in"
    );

    let accepted = state.submit_sign_in(SignInForm {
        url: "http://127.0.0.1:3000".to_owned(),
        user: "vinicius".to_owned(),
        pass: "secret".to_owned(),
        label: "Work".to_owned(),
    });
    assert!(accepted, "the add-profile form must be accepted");
    wait_until(&mut state, Duration::from_secs(5), |s| {
        s.bootstrapped_profile
            .as_ref()
            .is_some_and(|profile| profile.as_str() == "work")
            && s.modal.is_none()
    });
    assert_eq!(state.route, Route::Home);
    assert_eq!(state.history_stack.len(), 0);
    assert!(matches!(state.library.detail, Detail::None));

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn route_entry_reloads_lists_and_missing_details_return_with_errors() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    wait_until(&mut state, Duration::from_secs(3), |s| {
        !s.library.albums.is_empty()
            && !s.library.artists.is_empty()
            && !s.library.tracks.is_empty()
    });
    let albums_before = server.album_fetches.load(Ordering::SeqCst);
    let artists_before = server.artist_fetches.load(Ordering::SeqCst);
    let tracks_before = server.track_page_fetches.load(Ordering::SeqCst);

    state.navigate(Route::Albums);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.route == Route::Albums
            && !s.library.albums.is_empty()
            && server.album_fetches.load(Ordering::SeqCst) > albums_before
    });
    state.navigate(Route::Home);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.route == Route::Home
            && server.album_fetches.load(Ordering::SeqCst) > albums_before + 1
            && server.artist_fetches.load(Ordering::SeqCst) > artists_before
            && server.track_page_fetches.load(Ordering::SeqCst) > tracks_before
    });

    for (route, fallback, key) in [
        (
            Route::AlbumDetail(Id::from(55)),
            Route::Albums,
            "common.album_missing",
        ),
        (
            Route::ArtistDetail(Id::from(10)),
            Route::Artists,
            "common.artist_missing",
        ),
        (
            Route::PlaylistDetail(Id::from(300)),
            Route::Playlists,
            "common.playlist_missing",
        ),
        (
            Route::SongDetail(Id::from(101)),
            Route::Tracks,
            "common.track_missing",
        ),
    ] {
        state.navigate(route);
        let request = state
            .pending
            .detail
            .ok_or_else(|| CoreError::Storage(format!("missing detail request for {route:?}")))?;
        state.apply_event(Event::Error {
            request_id: Some(request),
            error: CoreError::NotFound("gone".to_owned()),
        });
        let expected = state.locale().t(key).to_string();
        assert_eq!(state.route, fallback);
        assert!(
            matches!(&state.banner, Some((crate::state::Banner::Error(text), _)) if *text == expected),
            "missing detail must show {key}: {:?}",
            state.banner
        );
        assert!(matches!(state.library.detail, Detail::None));
    }

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn stale_pages_after_route_reload_are_ignored() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    wait_until(&mut state, Duration::from_secs(3), |s| {
        !s.library.albums.is_empty()
    });
    state.library.albums_cursor = 100;
    state.library.albums_total = 200;
    state.navigate(Route::Albums);
    let discarded_album = album(99, "Stale Album", &artist_ref(1, "Daft Punk"));
    state.apply_event(Event::AlbumsLoaded {
        request_id: RequestId(999),
        page: Page {
            items: vec![discarded_album],
            total: 200,
            offset: 100,
            limit: 100,
        },
    });
    assert!(
        !state
            .library
            .albums
            .iter()
            .any(|album| album.title == "Stale Album"),
        "a page from before the route reload must be ignored"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
