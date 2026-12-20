use std::path::PathBuf;
use std::sync::Arc;

use claveso_core::protocol::{Id, Related};
use claveso_core::testing::{FakeServer, Fixtures, artist};
use claveso_core::{CoreHandle, Event};
use rune::{Env, Runtime, TextEdit};

use super::{scroll_into_pane, signed_in_app_with, tap, wait_state};
use crate::fixtures::{fixtures, start_fake_core};
use crate::shell;
use crate::state::{AppState, Detail, Route};

#[test]
fn related_sections_render_and_play_tracks() -> Result<(), String> {
    let fixture = fixtures();
    let tracks = fixture.album_details[0].tracks.clone();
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
            items: vec![tracks[0].clone()],
            sources: vec!["lastfm".to_owned()],
            pending: false,
        })],
    );
    let (mut rt, core, _server, root) = signed_in_app_with(server)?;

    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    assert!(wait_state(&mut rt, |s| {
        matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10))
            && s.library.top_tracks.loaded
            && s.library.similar_artists.loaded
    }));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("artist-top-tracks").is_some());
    assert!(rt.find("artist-top-track-101").is_some());
    assert!(rt.find("artist-similar-11").is_some());

    tap(&mut rt, "artist-top-track-101")?;
    assert!(wait_state(&mut rt, |s| {
        s.snapshot
            .now_playing
            .track
            .as_ref()
            .is_some_and(|track| track.id == Id::from(101))
    }));

    rt.state.navigate(Route::SongDetail(Id::from(101)));
    assert!(wait_state(&mut rt, |s| {
        s.library.similar_tracks.loaded && matches!(&s.library.detail, Detail::None)
    }));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("song-similar-tracks").is_some());
    assert!(rt.find("song-similar-track-101").is_some());

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

pub(super) fn mount_sized(
    server: Arc<FakeServer>,
    w: f32,
    h: f32,
) -> Result<(Runtime<AppState>, CoreHandle, Arc<FakeServer>, PathBuf), String> {
    let (core, root) = start_fake_core(&server).map_err(|err| err.to_string())?;
    let mut state = AppState::default();
    state.attach_image_cache(Arc::new(|| {}));
    state.attach_core(core.clone());
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(state, shell::view, (w, h), env);
    rt.frame(0.0);
    rt.state.sign_in.user = TextEdit::new("vinicius");
    rt.state.sign_in.pass = TextEdit::new("secret");
    rt.invalidate();
    tap(&mut rt, "signin-submit")?;
    assert!(
        wait_state(&mut rt, |s| s.modal.is_none()
            && !s.library.playlists.is_empty()),
        "expected sign-in at {w}x{h}"
    );
    Ok((rt, core, server, root))
}

fn related_fixtures() -> (Fixtures, Arc<FakeServer>) {
    let fixture = fixtures();
    let tracks = fixture.album_details[0].tracks.clone();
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
            items: vec![tracks[0].clone()],
            sources: vec!["lastfm".to_owned()],
            pending: false,
        })],
    );
    (fixtures(), server)
}

#[test]
fn related_sections_fit_across_window_sizes() -> Result<(), String> {
    for (w, h) in [(960.0, 640.0), (1220.0, 760.0), (1440.0, 900.0)] {
        let (_, server) = related_fixtures();
        let (mut rt, core, _server, root) = mount_sized(server, w, h)?;
        rt.state.navigate(Route::ArtistDetail(Id::from(10)));
        assert!(wait_state(&mut rt, |s| {
            matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10))
                && s.library.top_tracks.loaded
                && s.library.similar_artists.loaded
        }));
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let pane = rt
            .presented("main-pane")
            .map(|(rect, _)| rect)
            .ok_or_else(|| format!("missing main-pane at {w}x{h}"))?;
        for key in [
            "artist-top-tracks",
            "artist-top-track-101",
            "artist-similar-artists",
            "artist-similar-11",
        ] {
            scroll_into_pane(&mut rt, key, pane)?;
            let rect = rt
                .presented(key)
                .map(|(rect, _)| rect)
                .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))?;
            assert!(
                rect[0] >= pane[0] - 1.0 && rect[0] + rect[2] <= pane[0] + pane[2] + 1.0,
                "{key} overflowed the main pane at {w}x{h}: {rect:?} pane={pane:?}"
            );
        }

        rt.state.navigate(Route::SongDetail(Id::from(101)));
        assert!(wait_state(&mut rt, |s| {
            s.library.similar_tracks.loaded && s.library.track_cache.contains_key(&Id::from(101))
        }));
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let pane = rt
            .presented("main-pane")
            .map(|(rect, _)| rect)
            .ok_or_else(|| format!("missing main-pane at {w}x{h}"))?;
        for key in ["song-similar-tracks", "song-similar-track-101"] {
            scroll_into_pane(&mut rt, key, pane)?;
            let rect = rt
                .presented(key)
                .map(|(rect, _)| rect)
                .ok_or_else(|| format!("missing {key:?} at {w}x{h}"))?;
            assert!(
                rect[0] >= pane[0] - 1.0 && rect[0] + rect[2] <= pane[0] + pane[2] + 1.0,
                "{key} overflowed the main pane at {w}x{h}: {rect:?} pane={pane:?}"
            );
        }
        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn related_sections_show_pending_and_empty_states() -> Result<(), String> {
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
    server.set_similar_tracks(
        Id::from(101),
        vec![Some(Related {
            items: Vec::new(),
            sources: Vec::new(),
            pending: false,
        })],
    );
    let (mut rt, core, _server, root) = mount_sized(server, 1440.0, 900.0)?;
    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    assert!(wait_state(&mut rt, |s| {
        s.library.top_tracks.loaded
            && s.library.top_tracks.pending
            && s.library.similar_artists.loaded
    }));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("artist-top-tracks-pending").is_some());
    assert!(rt.find("artist-similar-artists-status").is_some());

    rt.state.navigate(Route::SongDetail(Id::from(101)));
    assert!(wait_state(&mut rt, |s| {
        s.library.similar_tracks.loaded && s.library.track_cache.contains_key(&Id::from(101))
    }));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("song-similar-status").is_some());

    let abandoned = rt.state.pending.similar_tracks;
    rt.state.navigate(Route::Home);
    let before = rt.state.banner.clone();
    if let Some(request_id) = abandoned {
        rt.state.apply_event(Event::Error {
            request_id: Some(request_id),
            error: claveso_core::CoreError::Disconnected("late failure".to_owned()),
        });
    }
    assert_eq!(
        rt.state.banner, before,
        "an error from an abandoned related route must not show a banner"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
