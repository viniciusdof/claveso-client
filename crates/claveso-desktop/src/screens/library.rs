use claveso_core::Command;
use claveso_core::page_query;
use rune::{El, col};

use crate::state::{AppState, Route};
use crate::theme::{Palette, space};
use crate::widgets::{CoverSize, MediaRow, cover, media_row, page_title, placeholder_text};
use claveso_core::format as fmt;

fn list(key: &'static str, title: String, p: Palette) -> El {
    col()
        .key(key)
        .w_full()
        .gap(space::MD)
        .child(page_title(title, p))
}

fn load_more(
    total: i64,
    cursor: i64,
    key: &'static str,
    p: Palette,
    query: impl Fn(i64) -> Command + 'static,
) -> Option<El> {
    if total <= cursor {
        return None;
    }
    Some(
        media_row(
            MediaRow {
                key: key.to_owned(),
                title: "Load more".to_owned(),
                subtitle: None,
                trailing: Some(format!("{} remaining", total - cursor)),
                thumb: None,
            },
            p,
        )
        .role("button")
        .on_press(move |s: &mut AppState| s.dispatch(query(cursor))),
    )
}

pub(crate) fn albums(state: &AppState) -> El {
    let p = state.palette();
    if state.library.albums.is_empty() {
        return list("albums-view", "Albums".to_owned(), p)
            .child(placeholder_text("No albums in this library yet.", p));
    }
    state
        .library
        .albums
        .iter()
        .fold(list("albums-view", "Albums".to_owned(), p), |acc, album| {
            let album_id = album.id;
            acc.child(
                media_row(
                    MediaRow {
                        key: format!("albums-item-{album_id}"),
                        title: album.title.clone(),
                        subtitle: Some(fmt::artists(&album.artists)),
                        trailing: Some(fmt::plural(album.track_count, "track")),
                        thumb: Some(cover(state, Some(album_id), CoverSize::Thumb, &album.title)),
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.navigate(Route::AlbumDetail(album_id))),
            )
        })
}

pub(crate) fn artists(state: &AppState) -> El {
    let p = state.palette();
    if state.library.artists.is_empty() {
        return list("artists-view", "Artists".to_owned(), p)
            .child(placeholder_text("No artists in this library yet.", p));
    }
    state.library.artists.iter().fold(
        list("artists-view", "Artists".to_owned(), p),
        |acc, artist| {
            let artist_id = artist.id;
            acc.child(
                media_row(
                    MediaRow {
                        key: format!("artists-item-{artist_id}"),
                        title: artist.name.clone(),
                        subtitle: None,
                        trailing: None,
                        thumb: None,
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id))),
            )
        },
    )
}

pub(crate) fn playlists(state: &AppState) -> El {
    let p = state.palette();
    if state.library.playlists.is_empty() {
        return list("playlists-view", "Playlists".to_owned(), p).child(placeholder_text(
            "No playlists yet. Create one from the sidebar.",
            p,
        ));
    }
    state.library.playlists.iter().fold(
        list("playlists-view", "Playlists".to_owned(), p),
        |acc, pl| {
            let pl_id = pl.id;
            acc.child(
                media_row(
                    MediaRow {
                        key: format!("playlists-item-{pl_id}"),
                        title: pl.name.clone(),
                        subtitle: None,
                        trailing: Some(
                            pl.track_count
                                .map_or_else(|| "Smart".to_owned(), |c| fmt::plural(c, "track")),
                        ),
                        thumb: None,
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.navigate(Route::PlaylistDetail(pl_id))),
            )
        },
    )
}

pub(crate) fn history(state: &AppState) -> El {
    let p = state.palette();
    let title = format!(
        "Listening History ({} queued offline)",
        state.snapshot.pending_history_count
    );
    if state.library.history.is_empty() {
        return list("history-view", title, p).child(placeholder_text("Nothing played yet.", p));
    }
    let mut out = state.library.history.iter().enumerate().fold(
        list("history-view", title, p),
        |acc, (idx, entry)| {
            let track = entry
                .track
                .as_ref()
                .or_else(|| entry.track_id.and_then(|id| state.resolve_track(id)));
            let title = match (entry.track_id, track) {
                (_, Some(t)) => t.title.clone(),
                (Some(id), None) => format!("Track #{id}"),
                (None, None) => "Deleted track".to_owned(),
            };
            let row = media_row(
                MediaRow {
                    key: format!("history-row-{idx}"),
                    title,
                    subtitle: track.map(|t| fmt::artists(&t.artists)),
                    trailing: Some(fmt::history_outcome(entry)),
                    thumb: None,
                },
                p,
            );
            acc.child(match entry.track_id {
                Some(id) => row.role("button").on_press(move |s: &mut AppState| {
                    s.dispatch(Command::PlayQueue {
                        tracks: vec![id],
                        start_index: 0,
                    });
                }),
                None => row,
            })
        },
    );
    if let Some(more) = load_more(
        state.library.history_total,
        state.library.history_cursor,
        "history-more",
        p,
        |offset| Command::LoadHistory {
            query: page_query(Some(offset)),
        },
    ) {
        out = out.child(more);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::load_more;
    use crate::theme::{Theme, ThemeVariant};
    use claveso_core::Command;
    use claveso_core::page_query;

    fn query(offset: i64) -> Command {
        Command::LoadHistory {
            query: page_query(Some(offset)),
        }
    }

    #[test]
    fn load_more_stops_once_the_total_is_loaded() {
        let palette = Theme::new(ThemeVariant::Dark).palette;
        assert!(load_more(5, 2, "history-more", palette, query).is_some());
        assert!(load_more(2, 2, "history-more", palette, query).is_none());
    }
}
