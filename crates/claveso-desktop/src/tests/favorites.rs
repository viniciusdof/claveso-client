use claveso_core::protocol::{AlbumSort, FavoriteKind, Id};
use claveso_core::testing::FakeServer;
use claveso_core::{Command, LibraryFilter};

use super::{open_album, signed_in_app, tap, wait_state};
use crate::state::{Detail, Route};

fn writes(server: &FakeServer) -> Vec<(FavoriteKind, Id, bool)> {
    server
        .favorite_writes
        .lock()
        .map_or_default(|writes| writes.clone())
}

fn wrote(server: &FakeServer, kind: FavoriteKind, id: i64, favorite: bool) -> bool {
    writes(server).contains(&(kind, Id::from(id), favorite))
}

#[test]
fn album_row_star_favorites_the_album() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    rt.state.navigate(Route::Albums);
    rt.invalidate();
    assert!(wait_state(&mut rt, |s| s.route == Route::Albums
        && !s.library.albums.is_empty()));

    tap(&mut rt, "albums-item-55-favorite")?;
    assert!(
        wait_state(&mut rt, |_| wrote(&server, FavoriteKind::Album, 55, true)),
        "expected the album row star to favorite album 55"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn tracks_row_star_updates_the_listed_track() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    rt.state.navigate(Route::Tracks);
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| s.route == Route::Tracks
            && !s.library.tracks.is_empty()),
        "expected the tracks browser to load a page"
    );
    let first = rt.state.library.tracks[0].id;
    tap(&mut rt, &format!("tracks-item-{first}-favorite"))?;
    assert!(
        wait_state(&mut rt, |s| wrote(
            &server,
            FavoriteKind::Track,
            first.get(),
            true
        ) && s.library.tracks[0].favorite),
        "expected the row star to mark the listed track as favorite"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn detail_stars_toggle_album_track_and_artist_favorites() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    open_album(&mut rt)?;

    tap(&mut rt, "album-favorite")?;
    assert!(
        wait_state(&mut rt, |s| wrote(&server, FavoriteKind::Album, 55, true)
            && matches!(&s.library.detail, Detail::Album(detail) if detail.album.favorite)),
        "expected the album star to favorite album 55"
    );
    tap(&mut rt, "album-favorite")?;
    assert!(
        wait_state(&mut rt, |_| wrote(&server, FavoriteKind::Album, 55, false)),
        "expected the second album star press to unfavorite album 55"
    );

    tap(&mut rt, "album-track-101-favorite")?;
    assert!(
        wait_state(&mut rt, |s| wrote(&server, FavoriteKind::Track, 101, true)
            && matches!(&s.library.detail, Detail::Album(detail) if detail
            .tracks
            .iter()
            .any(|track| track.id == Id::from(101) && track.favorite))),
        "expected the track star to favorite track 101"
    );

    rt.state.navigate(Route::ArtistDetail(Id::from(10)));
    rt.invalidate();
    assert!(
        wait_state(
            &mut rt,
            |s| matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10))
        ),
        "expected the artist detail"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("artist-favorite").is_some(),
        "artist star must render"
    );

    tap(&mut rt, "artist-favorite")?;
    assert!(
        wait_state(&mut rt, |s| wrote(&server, FavoriteKind::Artist, 10, true)
            && matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.favorite)),
        "expected the artist star to favorite artist 10"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorite_changed_patches_lists_and_track_cache() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    assert!(wait_state(&mut rt, |s| !s.library.artists.is_empty()));

    let _ = core.dispatch(Command::SetFavorite {
        kind: FavoriteKind::Album,
        id: Id::from(55),
        favorite: true,
    });
    let _ = core.dispatch(Command::SetFavorite {
        kind: FavoriteKind::Artist,
        id: Id::from(10),
        favorite: true,
    });
    assert!(
        wait_state(&mut rt, |s| {
            s.library
                .albums
                .iter()
                .any(|album| album.id == Id::from(55) && album.favorite)
                && s.library
                    .artists
                    .iter()
                    .any(|artist| artist.id == Id::from(10) && artist.favorite)
        }),
        "expected FavoriteChanged to patch the album and artist lists"
    );

    open_album(&mut rt)?;
    let _ = core.dispatch(Command::SetFavorite {
        kind: FavoriteKind::Track,
        id: Id::from(101),
        favorite: true,
    });
    assert!(
        wait_state(&mut rt, |s| s
            .library
            .track_cache
            .get(&Id::from(101))
            .is_some_and(|track| track.favorite)
            && matches!(&s.library.detail, Detail::Album(detail) if detail
                .tracks
                .iter()
                .any(|track| track.id == Id::from(101) && track.favorite))),
        "expected FavoriteChanged to patch the track cache and the album detail"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorites_toggle_and_sort_cycle_change_filter_and_reload_from_zero() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    assert_eq!(rt.state.library.filter, LibraryFilter::default());

    rt.state.navigate(Route::Albums);
    rt.invalidate();
    assert!(wait_state(&mut rt, |s| s.route == Route::Albums
        && !s.library.albums.is_empty()));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("albums-favorites-toggle").is_some());
    assert!(rt.find("albums-sort").is_some());

    tap(&mut rt, "albums-favorites-toggle")?;
    assert!(rt.state.library.filter.favorites_only);
    assert!(
        wait_state(&mut rt, |s| s.library.filter.favorites_only
            && !s.library.albums.is_empty()
            && !s.library.artists.is_empty()),
        "expected the favorites toggle to reload both lists"
    );

    for expected in [
        AlbumSort::Artist,
        AlbumSort::ReleaseDate,
        AlbumSort::Added,
        AlbumSort::Title,
    ] {
        tap(&mut rt, "albums-sort")?;
        assert_eq!(rt.state.library.filter.sort, expected);
    }

    rt.state.navigate(Route::Artists);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("artists-favorites-toggle").is_some());

    rt.state.toggle_favorites();
    assert!(!rt.state.library.filter.favorites_only);
    assert!(
        rt.state.library.albums.is_empty() && rt.state.library.artists.is_empty(),
        "expected a page-zero reload to clear both lists first"
    );
    assert!(wait_state(&mut rt, |s| !s.library.albums.is_empty()
        && !s.library.artists.is_empty()));

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
