use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::page_query;

use super::{Action, Row, ScreenView, play_track};
use crate::state::{AppState, Route};

fn empty(mut view: ScreenView, placeholder: &str) -> ScreenView {
    if view.rows.is_empty() {
        view.intro = Some(placeholder.to_owned());
    }
    view
}

fn load_more(total: i64, cursor: i64, query: impl Fn(i64) -> Command + 'static) -> Option<Row> {
    if total <= cursor {
        return None;
    }
    Some(Row::new(
        "Load more…",
        format!("{} remaining", total - cursor),
        Action::command(query(cursor)),
    ))
}

pub(crate) fn albums(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new("Albums", fmt::plural(state.library.albums_total, "album"));
    out.rows = state
        .library
        .albums
        .iter()
        .map(|album| {
            Row::new(
                album.title.clone(),
                format!(
                    "{} · {}",
                    fmt::artists(&album.artists),
                    fmt::plural(album.track_count, "track")
                ),
                Action::Go(Route::AlbumDetail(album.id)),
            )
        })
        .collect();
    empty(out, "No albums in this library yet.")
}

pub(crate) fn artists(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new(
        "Artists",
        fmt::plural(state.library.artists_total, "artist"),
    );
    out.rows = state
        .library
        .artists
        .iter()
        .map(|artist| {
            Row::new(
                artist.name.clone(),
                "",
                Action::Go(Route::ArtistDetail(artist.id)),
            )
        })
        .collect();
    empty(out, "No artists in this library yet.")
}

pub(crate) fn playlists(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new(
        "Playlists",
        fmt::plural(state.library.playlists_total, "playlist"),
    );
    out.rows = state
        .library
        .playlists
        .iter()
        .map(|pl| {
            let count = pl
                .track_count
                .map_or_else(|| "Smart".to_owned(), |c| fmt::plural(c, "track"));
            Row::new(
                pl.name.clone(),
                count,
                Action::Go(Route::PlaylistDetail(pl.id)),
            )
            .playlist(pl.id)
        })
        .collect();
    empty(out, "No playlists yet. Press n to create one.")
}

pub(crate) fn history(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new(
        format!(
            "Listening History ({} queued offline)",
            state.snapshot.pending_history_count
        ),
        fmt::plural(state.library.history_total, "listen"),
    );
    out.rows = state
        .library
        .history
        .iter()
        .map(|entry| {
            let track = entry
                .track
                .as_ref()
                .or_else(|| entry.track_id.and_then(|id| state.resolve_track(id)));
            let title = match (entry.track_id, track) {
                (_, Some(t)) => t.title.clone(),
                (Some(id), None) => format!("Track #{id}"),
                (None, None) => "Deleted track".to_owned(),
            };
            let desc = match track {
                Some(t) => format!(
                    "{} · {}",
                    fmt::artists(&t.artists),
                    fmt::history_outcome(entry)
                ),
                None => fmt::history_outcome(entry),
            };
            match entry.track_id {
                Some(id) => Row::new(title, desc, play_track(id)).track(id),
                None => Row::new(title, desc, Action::None),
            }
        })
        .collect();
    if let Some(more) = load_more(
        state.library.history_total,
        state.library.history_cursor,
        |offset| Command::LoadHistory {
            query: page_query(Some(offset)),
        },
    ) {
        out.rows.push(more);
    }
    empty(out, "Nothing played yet.")
}

#[cfg(test)]
mod tests {
    use super::load_more;
    use claveso_core::Command;
    use claveso_core::protocol::PageQuery;

    fn query(offset: i64) -> Command {
        Command::LoadHistory {
            query: PageQuery {
                offset: Some(offset),
                limit: None,
            },
        }
    }

    #[test]
    fn load_more_offers_the_next_offset_until_everything_is_loaded() {
        assert_eq!(
            load_more(5, 2, query).map(|row| row.desc),
            Some("3 remaining".to_owned())
        );
        assert!(load_more(2, 2, query).is_none());
    }
}
