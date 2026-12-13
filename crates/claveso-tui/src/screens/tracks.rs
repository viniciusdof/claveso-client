use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::protocol::{FavoriteKind, Track};
use claveso_core::tracks_query;

use super::library::{empty, filter_note, load_more};
use super::{Row, ScreenView, play_track};
use crate::state::AppState;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new(
        "Tracks",
        format!(
            "{}{}",
            fmt::plural(state.library.tracks_total, "track"),
            filter_note(&state.library.filter)
        ),
    );
    out.rows = state.library.tracks.iter().map(row).collect();
    let filter = state.library.filter.clone();
    if let Some(more) = load_more(
        state.library.tracks_total,
        state.library.tracks_cursor,
        move |offset| Command::LoadTracks {
            query: tracks_query(&filter, Some(offset)),
        },
    ) {
        out.rows.push(more);
    }
    empty(out, "No tracks in this library yet.")
}

fn row(track: &Track) -> Row {
    let mut parts = vec![fmt::artists(&track.artists)];
    if let Some(album) = &track.album {
        parts.push(album.title.clone());
    }
    parts.push(fmt::duration_ms(fmt::track_duration_ms(track)));
    Row::new(track.title.clone(), parts.join(" · "), play_track(track.id))
        .track(track.id)
        .favorite(FavoriteKind::Track, track.id, track.favorite)
}
