use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::page_query;
use claveso_core::protocol::{Favorite, FavoriteKind};

use super::library::{empty, load_more};
use super::{Action, Row, ScreenView, play_track};
use crate::state::{AppState, Route};

pub(crate) fn view(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new(
        "Favorites",
        fmt::plural(state.library.favorites_total, "favorite"),
    );
    out.rows = state.library.favorites.iter().map(row).collect();
    if let Some(more) = load_more(
        state.library.favorites_total,
        state.library.favorites_cursor,
        |offset| Command::LoadFavorites {
            query: page_query(Some(offset)),
        },
    ) {
        out.rows.push(more);
    }
    empty(
        out,
        "No favorites yet. Press s on a track, album, or artist.",
    )
}

fn row(item: &Favorite) -> Row {
    match item {
        Favorite::Track { track } => Row::new(
            track.title.clone(),
            format!(
                "{} · {}",
                fmt::artists(&track.artists),
                fmt::duration_ms(fmt::track_duration_ms(track))
            ),
            play_track(track.id),
        )
        .track(track.id)
        .favorite(FavoriteKind::Track, track.id, track.favorite),
        Favorite::Album { album } => Row::new(
            album.title.clone(),
            fmt::artists(&album.artists),
            Action::Go(Route::AlbumDetail(album.id)),
        )
        .favorite(FavoriteKind::Album, album.id, album.favorite),
        Favorite::Artist { artist } => Row::new(
            artist.name.clone(),
            "",
            Action::Go(Route::ArtistDetail(artist.id)),
        )
        .favorite(FavoriteKind::Artist, artist.id, artist.favorite),
    }
}
