use claveso_core::CoreError;
use claveso_core::protocol::Id;
use claveso_core::testing::FakeServer;

use super::related::mount_sized;
use super::{tap, wait_state};
use crate::fixtures::fixtures;
use crate::state::{Banner, Detail, Route};

#[test]
fn autoplay_action_queues_tracks_and_shows_errors() -> Result<(), String> {
    let fixture = fixtures();
    let queued_track = fixture.tracks[0].clone();
    let queued = queued_track.id;
    let server = FakeServer::new(fixture);
    server.set_autoplay_tracks(vec![queued_track]);
    let (mut rt, core, server, root) = mount_sized(server, 1440.0, 900.0)?;

    rt.state.navigate(Route::SongDetail(Id::from(101)));
    assert!(wait_state(&mut rt, |s| {
        s.library.track_cache.contains_key(&Id::from(101)) && s.library.similar_tracks.loaded
    }));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("song-autoplay-btn").is_some());
    tap(&mut rt, "song-autoplay-btn")?;
    assert!(
        wait_state(&mut rt, |s| {
            s.snapshot.connect.session.queue.contains(&queued)
                && matches!(&s.banner, Some(Banner::Info(text)) if text.contains("Added"))
        }),
        "autoplay must append through Connect and report success"
    );

    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    assert!(wait_state(&mut rt, |s| {
        matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10))
    }));
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("artist-autoplay-btn").is_some());
    server.fail_autoplay(Some(CoreError::NotConnected));
    tap(&mut rt, "artist-autoplay-btn")?;
    assert!(
        wait_state(&mut rt, |s| {
            let expected = s.locale().t("error.not_connected").to_string();
            matches!(&s.banner, Some(Banner::Error(text)) if *text == expected)
        }),
        "autoplay failures must show a localized error banner"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
