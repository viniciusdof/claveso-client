use claveso_core::protocol::Id;
use claveso_core::testing::{FakeServer, Fixtures, TINY_PNG};

use super::related::mount_sized;
use super::{scroll_into_pane, wait_state};
use crate::fixtures::fixtures;
use crate::state::{COVER_THUMB, Detail, ImageOwner, Route};

fn artist_image_fixtures(has_image: bool) -> Fixtures {
    let mut fixture = fixtures();
    for artist in &mut fixture.artists {
        artist.has_image = has_image;
    }
    for detail in &mut fixture.artist_details {
        detail.artist.has_image = has_image;
    }
    fixture
}

#[test]
fn artist_image_renders_and_fits_across_window_sizes() -> Result<(), String> {
    for (w, h) in [(960.0, 640.0), (1220.0, 760.0), (1440.0, 900.0)] {
        let server = FakeServer::new(artist_image_fixtures(true));
        server.set_artist_image(Id::from(10), "image/png", TINY_PNG, "\"v1\"");
        let (mut rt, core, _server, root) = mount_sized(server, w, h)?;
        rt.state.navigate(Route::ArtistDetail(Id::from(10)));
        rt.invalidate();
        assert!(
            wait_state(&mut rt, |s| {
                matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10))
                    && s.covers
                        .image(ImageOwner::Artist, Id::from(10), COVER_THUMB)
                        .is_some()
            }),
            "expected the artist image at {w}x{h}"
        );
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let pane = rt
            .presented("main-pane")
            .map(|(rect, _)| rect)
            .ok_or_else(|| format!("missing main-pane at {w}x{h}"))?;
        scroll_into_pane(&mut rt, "artist-image", pane)?;
        let rect = rt
            .presented("artist-image")
            .map(|(rect, _)| rect)
            .ok_or_else(|| format!("missing artist-image at {w}x{h}"))?;
        assert!(
            rect[0] >= pane[0] - 1.0 && rect[0] + rect[2] <= pane[0] + pane[2] + 1.0,
            "artist-image overflowed the main pane at {w}x{h}: {rect:?} pane={pane:?}"
        );
        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn missing_artist_image_keeps_the_placeholder() -> Result<(), String> {
    let server = FakeServer::new(artist_image_fixtures(true));
    let (mut rt, core, server, root) = mount_sized(server, 1440.0, 900.0)?;
    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    rt.invalidate();
    assert!(wait_state(&mut rt, |s| matches!(
        &s.library.detail,
        Detail::Artist(detail) if detail.artist.id == Id::from(10)
    )));
    for _ in 0..6 {
        rt.state.poll_core();
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("artist-image").is_some());
    assert!(
        rt.state
            .covers
            .image(ImageOwner::Artist, Id::from(10), COVER_THUMB)
            .is_none()
    );
    assert_eq!(
        server
            .artist_image_fetches
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "missing images must fail quietly without decoding"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn failed_artist_image_request_is_retried() -> Result<(), String> {
    let server = FakeServer::new(artist_image_fixtures(true));
    let (mut rt, core, server, root) = mount_sized(server, 1440.0, 900.0)?;
    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    rt.invalidate();
    assert!(wait_state(&mut rt, |s| matches!(
        &s.library.detail,
        Detail::Artist(detail) if detail.artist.id == Id::from(10)
    )));
    for _ in 0..6 {
        rt.state.poll_core();
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.state
            .covers
            .image(ImageOwner::Artist, Id::from(10), COVER_THUMB)
            .is_none()
    );
    server.set_artist_image(Id::from(10), "image/png", TINY_PNG, "\"late\"");
    rt.state.navigate(Route::Home);
    rt.invalidate();
    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| s
            .covers
            .image(ImageOwner::Artist, Id::from(10), COVER_THUMB)
            .is_some()),
        "a failed image request must be retried on the next visit"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
