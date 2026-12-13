use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::page_query;
use claveso_core::protocol::FavoriteKind;

use super::{Action, Row, ScreenView, play_track};
use crate::state::{AppState, Route};

pub(crate) fn empty(mut view: ScreenView, placeholder: &str) -> ScreenView {
    if view.rows.is_empty() {
        view.intro = Some(placeholder.to_owned());
    }
    view
}

pub(crate) fn load_more(
    total: i64,
    cursor: i64,
    query: impl Fn(i64) -> Command + 'static,
) -> Option<Row> {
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
    let mut out = ScreenView::new(
        "Albums",
        format!(
            "{}{}",
            fmt::plural(state.library.albums_total, "album"),
            filter_note(&state.library.filter)
        ),
    );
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
            .favorite(FavoriteKind::Album, album.id, album.favorite)
        })
        .collect();
    empty(out, "No albums in this library yet.")
}

pub(crate) fn artists(state: &AppState) -> ScreenView {
    let mut out = ScreenView::new(
        "Artists",
        format!(
            "{}{}",
            fmt::plural(state.library.artists_total, "artist"),
            filter_note(&state.library.filter)
        ),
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
            .favorite(FavoriteKind::Artist, artist.id, artist.favorite)
        })
        .collect();
    empty(out, "No artists in this library yet.")
}

pub(crate) fn filter_note(filter: &claveso_core::LibraryFilter) -> String {
    let mut parts = Vec::new();
    if filter.favorites_only {
        parts.push("Favorites".to_owned());
    }
    if filter.sort != claveso_core::protocol::AlbumSort::Title {
        parts.push(format!("Sort: {sort}", sort = sort_label(filter.sort)));
    }
    let query = filter.to_query_string();
    if !query.is_empty() {
        parts.push(query);
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" · {}", parts.join(" · "))
    }
}

fn sort_label(sort: claveso_core::protocol::AlbumSort) -> &'static str {
    match sort {
        claveso_core::protocol::AlbumSort::Title => "Title",
        claveso_core::protocol::AlbumSort::Artist => "Artist",
        claveso_core::protocol::AlbumSort::ReleaseDate => "Release Date",
        claveso_core::protocol::AlbumSort::Added => "Added",
        claveso_core::protocol::AlbumSort::Random => "Random",
    }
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
                Some(id) => {
                    let mut row = Row::new(title, desc, play_track(id)).track(id);
                    if let Some(track) = &entry.track {
                        row = row.favorite(FavoriteKind::Track, track.id, track.favorite);
                    }
                    row
                }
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
