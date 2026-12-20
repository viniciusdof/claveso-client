use std::time::Duration;

use claveso_core::CoreError;
use claveso_core::protocol::{EnabledConnector, Id, Related};
use claveso_core::testing::{FakeServer, artist};

use super::{fixtures, signed_in_state, wait_until};
use crate::screens::Action;
use crate::state::{Detail, Route};
use claveso_core::Event;

#[test]
fn related_sections_render_rows_actions_and_sources() -> Result<(), CoreError> {
    let mut fixture = fixtures();
    let tracks = fixture.album_details[0].tracks.clone();
    fixture.connectors = vec![EnabledConnector {
        id: "lastfm".to_owned(),
        name: "Last.fm".to_owned(),
        capabilities: Vec::new(),
    }];
    let server = FakeServer::new(fixture);
    server.set_artist_top_tracks(
        Id::from(10),
        vec![Some(Related {
            items: vec![tracks[0].clone()],
            sources: vec!["lastfm".to_owned()],
            pending: false,
        })],
    );
    server.set_similar_artists(
        Id::from(10),
        vec![Some(Related {
            items: vec![artist(11, "Julian Casablancas")],
            sources: vec!["deezer".to_owned()],
            pending: false,
        })],
    );
    server.set_similar_tracks(
        Id::from(101),
        vec![Some(Related {
            items: vec![tracks[1].clone()],
            sources: vec!["lastfm".to_owned()],
            pending: false,
        })],
    );
    let (mut state, core, root) = signed_in_state(&server)?;

    state.navigate(Route::ArtistDetail(Id::from(10)));
    wait_until(&mut state, Duration::from_secs(3), |s| {
        matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10))
            && s.library.top_tracks.loaded
            && s.library.similar_artists.loaded
    });
    let view = crate::screens::view(&state);
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == tracks[0].title && matches!(row.action, Action::Commands(_)))
    );
    assert!(view.rows.iter().any(|row| row.label == "Julian Casablancas"
        && row.action == Action::Go(Route::ArtistDetail(Id::from(11)))));
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == "Suggested by Last.fm")
    );
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == "Suggested by connected services")
    );

    state.navigate(Route::SongDetail(Id::from(101)));
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.library.similar_tracks.loaded
    });
    let view = crate::screens::view(&state);
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == tracks[1].title && matches!(row.action, Action::Commands(_)))
    );
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == "Suggested by Last.fm")
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn related_sections_show_pending_and_empty_labels() -> Result<(), CoreError> {
    let fixture = fixtures();
    let tracks = fixture.album_details[0].tracks.clone();
    let server = FakeServer::new(fixture);
    server.set_artist_top_tracks(
        Id::from(10),
        vec![Some(Related {
            items: vec![tracks[0].clone()],
            sources: Vec::new(),
            pending: true,
        })],
    );
    server.set_similar_artists(
        Id::from(10),
        vec![Some(Related {
            items: Vec::new(),
            sources: Vec::new(),
            pending: false,
        })],
    );
    let (mut state, core, root) = signed_in_state(&server)?;
    state.navigate(Route::ArtistDetail(Id::from(10)));
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.library.top_tracks.loaded
            && s.library.similar_artists.loaded
            && s.library.top_tracks.pending
    });
    let view = crate::screens::view(&state);
    assert!(view.rows.iter().any(|row| row.label == tracks[0].title));
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == "Looking for more recommendations…")
    );
    assert!(
        view.rows
            .iter()
            .any(|row| row.label == "No related items found")
    );

    let abandoned = state.pending.top_tracks;
    state.navigate(Route::Home);
    let before = state.banner.clone();
    if let Some(request_id) = abandoned {
        state.apply_event(Event::Error {
            request_id: Some(request_id),
            error: CoreError::Disconnected("late failure".to_owned()),
        });
    }
    assert_eq!(
        state.banner, before,
        "an error from an abandoned related route must not show a banner"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
