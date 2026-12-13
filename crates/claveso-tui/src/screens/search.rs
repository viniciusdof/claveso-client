use claveso_core::format as fmt;
use claveso_core::protocol::FavoriteKind;

use super::{Action, Row, ScreenView, play_track};
use crate::state::{AppState, Route};

const CARD_LIMIT: usize = 5;
const ARTIST_LIMIT: usize = 6;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let Some(res) = &state.library.search_results else {
        return ScreenView::new(
            "Search",
            "Type a query in the search bar above and press Enter.",
        );
    };
    let mut out = ScreenView::new(
        format!("Search · {}", state.search_query),
        format!(
            "{} · {} · {}",
            fmt::plural(res.tracks.len(), "track"),
            fmt::plural(res.albums.len(), "album"),
            fmt::plural(res.artists.len(), "artist")
        ),
    );
    if !res.tracks.is_empty() {
        out.rows.extend(res.tracks.iter().map(|track| {
            Row::new(
                format!("Track  {}", track.title),
                format!(
                    "{} · {}",
                    fmt::artists(&track.artists),
                    fmt::duration_ms(fmt::track_duration_ms(track))
                ),
                play_track(track.id),
            )
            .track(track.id)
            .favorite(FavoriteKind::Track, track.id, track.favorite)
        }));
    }
    if !res.albums.is_empty() {
        out.rows
            .extend(res.albums.iter().take(CARD_LIMIT).map(|album| {
                Row::new(
                    format!("Album  {}", album.title),
                    fmt::artists(&album.artists),
                    Action::Go(Route::AlbumDetail(album.id)),
                )
                .favorite(FavoriteKind::Album, album.id, album.favorite)
            }));
    }
    if !res.artists.is_empty() {
        out.rows
            .extend(res.artists.iter().take(ARTIST_LIMIT).map(|artist| {
                Row::new(
                    format!("Artist  {}", artist.name),
                    "",
                    Action::Go(Route::ArtistDetail(artist.id)),
                )
                .favorite(FavoriteKind::Artist, artist.id, artist.favorite)
            }));
    }
    if state.search_next.is_some() {
        out.rows.push(Row::new(
            "Load more…",
            "Next page of results",
            Action::LoadMoreSearch,
        ));
    }
    out
}
