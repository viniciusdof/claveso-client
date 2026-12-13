use claveso_core::Command;
use claveso_core::protocol::{Favorite, FavoriteKind, Id};

use super::{signed_in_app, tap, wait_state};
use crate::state::Route;

fn keys(state: &crate::state::AppState) -> Vec<(u8, Id)> {
    state
        .library
        .favorites
        .iter()
        .map(|favorite| match favorite {
            Favorite::Track { track } => (0, track.id),
            Favorite::Album { album } => (1, album.id),
            Favorite::Artist { artist } => (2, artist.id),
        })
        .collect()
}

#[test]
fn favorites_route_renders_mixed_kinds_and_clears_the_star() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    rt.state.navigate(Route::Favorites);
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| s.route == Route::Favorites
            && s.library.favorites_total == 3
            && s.library.favorites.len() == 3),
        "expected the fixture favorites page"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    for key in [
        "favorites-item-track-101",
        "favorites-item-album-55",
        "favorites-item-artist-10",
    ] {
        assert!(rt.find(key).is_some(), "{key} must render");
    }

    let _ = core.dispatch(Command::SetFavorite {
        kind: FavoriteKind::Track,
        id: Id::from(101),
        favorite: false,
    });
    assert!(
        wait_state(&mut rt, |s| {
            s.library.favorites.len() == 3
                && matches!(s.library.favorites.first(), Some(Favorite::Track { track })
                    if track.id == Id::from(101) && !track.favorite)
        }),
        "expected FavoriteChanged to clear the star and keep the row"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn favorites_pages_append_without_duplicates() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    server.set_page_size(1);
    rt.state.library.favorites.clear();
    rt.state.library.favorites_total = 0;
    rt.state.library.favorites_cursor = 0;
    rt.state.navigate(Route::Favorites);
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| s.route == Route::Favorites
            && s.library.favorites_total == 3
            && s.library.favorites.len() == 1),
        "expected the first favorites page"
    );

    for expected in 2..=3 {
        tap(&mut rt, "favorites-load-more")?;
        assert!(
            wait_state(&mut rt, |s| s.library.favorites.len() == expected),
            "expected favorites page to grow to {expected}"
        );
    }

    let keys = keys(&rt.state);
    assert_eq!(keys.len(), 3);
    let mut unique = keys.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 3, "favorites must not repeat across pages");

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
