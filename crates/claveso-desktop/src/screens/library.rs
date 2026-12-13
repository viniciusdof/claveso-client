use claveso_core::Command;
use claveso_core::page_query;
use claveso_core::protocol::{Album, AlbumSort, Artist, FavoriteKind};
use rune::{El, col, row, text};

use crate::state::{AppState, Route};
use crate::theme::{Palette, TYPE_CAPTION, space};
use crate::widgets::{
    CoverSize, MediaRow, chip, cover, favorite_button, media_row, page_title, placeholder_text,
};
use claveso_core::format as fmt;

fn list(key: &'static str, title: String, p: Palette) -> El {
    col()
        .key(key)
        .w_full()
        .gap(space::MD)
        .child(page_title(title, p))
}

pub(crate) fn load_more(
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
    let mut out = list("albums-view", "Albums".to_owned(), p).child(album_controls(state));
    if let Some(note) = filter_note(state, true) {
        out = out.child(note);
    }
    if state.library.albums.is_empty() {
        return out.child(placeholder_text("No albums in this library yet.", p));
    }
    state
        .library
        .albums
        .iter()
        .fold(out, |acc, album| acc.child(album_row(state, album)))
}

/// One-line summary of the filters currently narrowing a library list.
pub(crate) fn filter_note(state: &AppState, sort: bool) -> Option<El> {
    let p = state.palette();
    let filter = &state.library.filter;
    let mut parts: Vec<String> = Vec::new();
    if filter.favorites_only {
        parts.push("Favorites".to_owned());
    }
    if sort {
        parts.push(format!("Sort: {}", sort_label(filter.sort)));
    }
    if let Some(genre) = &filter.genre {
        parts.push(format!("Genre: {genre}"));
    }
    if let Some(year) = filter.year {
        parts.push(format!("Year: {year}"));
    }
    if let Some(compilation) = filter.compilation {
        parts.push(
            if compilation {
                "Compilations only"
            } else {
                "No compilations"
            }
            .to_owned(),
        );
    }
    (!parts.is_empty()).then(|| text(parts.join(" · ")).font(TYPE_CAPTION).color(p.soft))
}

fn album_controls(state: &AppState) -> El {
    let p = state.palette();
    let filter = &state.library.filter;
    row()
        .key("albums-controls")
        .w_full()
        .flex_wrap()
        .gap(space::SM)
        .child(chip(
            "albums-favorites-toggle",
            "Favorites",
            filter.favorites_only,
            p,
            |s: &mut AppState| s.toggle_favorites(),
        ))
        .child(chip(
            "albums-sort",
            format!("Sort: {}", sort_label(filter.sort)),
            false,
            p,
            |s: &mut AppState| s.cycle_album_sort(),
        ))
        .child(chip(
            "albums-genre",
            "Genre",
            filter.genre.is_some(),
            p,
            |s: &mut AppState| s.open_genres(),
        ))
        .child(chip(
            "albums-filters",
            "Filters",
            filter.genre.is_some() || filter.year.is_some() || filter.compilation.is_some(),
            p,
            |s: &mut AppState| s.start_filters(),
        ))
}

fn sort_label(sort: AlbumSort) -> &'static str {
    match sort {
        AlbumSort::Title => "Title",
        AlbumSort::Artist => "Artist",
        AlbumSort::ReleaseDate => "Release Date",
        AlbumSort::Added => "Added",
        AlbumSort::Random => "Random",
    }
}

fn album_row(state: &AppState, album: &Album) -> El {
    let p = state.palette();
    let album_id = album.id;
    row()
        .w_full()
        .gap(space::SM)
        .center_y()
        .child(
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
            .grow(1.0)
            .role("button")
            .on_press(move |s: &mut AppState| s.navigate(Route::AlbumDetail(album_id))),
        )
        .child(favorite_button(
            format!("albums-item-{album_id}-favorite"),
            FavoriteKind::Album,
            album_id,
            album.favorite,
            p,
        ))
}

pub(crate) fn artists(state: &AppState) -> El {
    let p = state.palette();
    let controls = row()
        .key("artists-controls")
        .w_full()
        .flex_wrap()
        .gap(space::SM)
        .child(chip(
            "artists-favorites-toggle",
            "Favorites",
            state.library.filter.favorites_only,
            p,
            |s: &mut AppState| s.toggle_favorites(),
        ))
        .child(chip(
            "artists-genre",
            "Genre",
            state.library.filter.genre.is_some(),
            p,
            |s: &mut AppState| s.open_genres(),
        ));
    let mut out = list("artists-view", "Artists".to_owned(), p).child(controls);
    if let Some(note) = filter_note(state, false) {
        out = out.child(note);
    }
    if state.library.artists.is_empty() {
        return out.child(placeholder_text("No artists in this library yet.", p));
    }
    state
        .library
        .artists
        .iter()
        .fold(out, |acc, artist| acc.child(artist_row(state, artist)))
}

fn artist_row(state: &AppState, artist: &Artist) -> El {
    let p = state.palette();
    let artist_id = artist.id;
    row()
        .w_full()
        .gap(space::SM)
        .center_y()
        .child(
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
            .grow(1.0)
            .role("button")
            .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id))),
        )
        .child(favorite_button(
            format!("artists-item-{artist_id}-favorite"),
            FavoriteKind::Artist,
            artist_id,
            artist.favorite,
            p,
        ))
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
