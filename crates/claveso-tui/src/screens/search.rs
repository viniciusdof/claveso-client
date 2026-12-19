use claveso_core::format as fmt;
use claveso_core::protocol::FavoriteKind;

use super::{Action, Row, ScreenView, play_track};
use crate::state::{AppState, Route};

const CARD_LIMIT: usize = 5;
const ARTIST_LIMIT: usize = 6;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let Some(res) = &state.library.search_results else {
        return ScreenView::new(l.t("common.search"), l.t("common.search_prompt"));
    };
    let mut out = ScreenView::new(
        format!("{} · {}", l.t("common.search"), state.search_query),
        format!(
            "{} · {} · {}",
            l.count("format.tracks", res.tracks.len()),
            l.count("format.albums", res.albums.len()),
            l.count("format.artists", res.artists.len())
        ),
    );
    if !res.tracks.is_empty() {
        out.rows.extend(res.tracks.iter().map(|track| {
            Row::new(
                format!("{}  {}", l.t("common.track"), track.title),
                format!(
                    "{} · {}",
                    fmt::artists(l, &track.artists),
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
                    format!("{}  {}", l.t("common.album"), album.title),
                    fmt::artists(l, &album.artists),
                    Action::Go(Route::AlbumDetail(album.id)),
                )
                .favorite(FavoriteKind::Album, album.id, album.favorite)
            }));
    }
    if !res.artists.is_empty() {
        out.rows
            .extend(res.artists.iter().take(ARTIST_LIMIT).map(|artist| {
                Row::new(
                    format!("{}  {}", l.t("common.artist"), artist.name),
                    "",
                    Action::Go(Route::ArtistDetail(artist.id)),
                )
                .favorite(FavoriteKind::Artist, artist.id, artist.favorite)
            }));
    }
    if state.search_next.is_some() {
        out.rows.push(Row::new(
            format!("{}…", l.t("common.load_more")),
            l.t("common.next_page"),
            Action::LoadMoreSearch,
        ));
    }
    out
}
