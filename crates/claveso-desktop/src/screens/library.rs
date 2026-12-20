use claveso_core::Command;
use claveso_core::page_query;
use claveso_core::protocol::{Album, AlbumSort, Artist, FavoriteKind};
use rune::{El, col, row, text};

use crate::state::{AppState, Route};
use crate::theme::{Palette, TYPE_CAPTION, space};
use crate::widgets::{
    CoverSize, MediaRow, artist_avatar, chip, cover, favorite_button, media_row, page_title,
    placeholder_text,
};
use claveso_core::format as fmt;
use claveso_core::i18n::Locale;

fn list(key: &'static str, title: String, p: Palette) -> El {
    col()
        .key(key)
        .w_full()
        .gap(space::MD)
        .child(page_title(title, p))
}

pub(crate) fn load_more(
    l: Locale,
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
                title: l.t("common.load_more").to_string(),
                subtitle: None,
                trailing: Some(
                    l.t("common.remaining")
                        .arg("count", total - cursor)
                        .to_string(),
                ),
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
    let l = state.locale();
    let mut out =
        list("albums-view", l.t("common.albums").to_string(), p).child(album_controls(state));
    if let Some(note) = filter_note(state, true) {
        out = out.child(note);
    }
    if state.library.albums.is_empty() {
        return out.child(placeholder_text(l.t("common.no_albums"), p));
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
    let l = state.locale();
    let filter = &state.library.filter;
    let mut parts: Vec<String> = Vec::new();
    if filter.favorites_only {
        parts.push(l.t("common.favorites").to_string());
    }
    if sort {
        parts.push(
            l.t("common.sort_by")
                .arg("sort", sort_label(l, filter.sort))
                .to_string(),
        );
    }
    if let Some(genre) = &filter.genre {
        parts.push(format!("{}: {genre}", l.t("common.genre")));
    }
    if let Some(year) = filter.year {
        parts.push(format!("{}: {year}", l.t("common.year")));
    }
    if let Some(compilation) = filter.compilation {
        parts.push(
            if compilation {
                l.t("common.compilations_only")
            } else {
                l.t("common.no_compilations")
            }
            .to_string(),
        );
    }
    (!parts.is_empty()).then(|| text(parts.join(" · ")).font(TYPE_CAPTION).color(p.soft))
}

fn album_controls(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let filter = &state.library.filter;
    row()
        .key("albums-controls")
        .w_full()
        .flex_wrap()
        .gap(space::SM)
        .child(chip(
            "albums-favorites-toggle",
            l.t("common.favorites"),
            filter.favorites_only,
            p,
            |s: &mut AppState| s.toggle_favorites(),
        ))
        .child(chip(
            "albums-sort",
            l.t("common.sort_by")
                .arg("sort", sort_label(l, filter.sort)),
            false,
            p,
            |s: &mut AppState| s.cycle_album_sort(),
        ))
        .child(chip(
            "albums-genre",
            l.t("common.genre"),
            filter.genre.is_some(),
            p,
            |s: &mut AppState| s.open_genres(),
        ))
        .child(chip(
            "albums-filters",
            l.t("common.filters"),
            filter.genre.is_some() || filter.year.is_some() || filter.compilation.is_some(),
            p,
            |s: &mut AppState| s.start_filters(),
        ))
}

fn sort_label(l: Locale, sort: AlbumSort) -> String {
    let label = match sort {
        AlbumSort::Title => l.t("common.sort.title"),
        AlbumSort::Artist => l.t("common.sort.artist"),
        AlbumSort::ReleaseDate => l.t("common.sort.release_date"),
        AlbumSort::Added => l.t("common.sort.added"),
        AlbumSort::Random => l.t("common.sort.random"),
    };
    label.into()
}

fn album_row(state: &AppState, album: &Album) -> El {
    let p = state.palette();
    let l = state.locale();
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
                    subtitle: Some(fmt::artists(l, &album.artists)),
                    trailing: Some(l.count("format.tracks", album.track_count).to_string()),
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
            state,
        ))
}

pub(crate) fn artists(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let controls = row()
        .key("artists-controls")
        .w_full()
        .flex_wrap()
        .gap(space::SM)
        .child(chip(
            "artists-favorites-toggle",
            l.t("common.favorites"),
            state.library.filter.favorites_only,
            p,
            |s: &mut AppState| s.toggle_favorites(),
        ))
        .child(chip(
            "artists-genre",
            l.t("common.genre"),
            state.library.filter.genre.is_some(),
            p,
            |s: &mut AppState| s.open_genres(),
        ));
    let mut out = list("artists-view", l.t("common.artists").to_string(), p).child(controls);
    if let Some(note) = filter_note(state, false) {
        out = out.child(note);
    }
    if state.library.artists.is_empty() {
        return out.child(placeholder_text(l.t("common.no_artists"), p));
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
                    thumb: Some(artist_avatar(
                        state,
                        artist_id,
                        &artist.name,
                        crate::theme::size::AVATAR_SM,
                    )),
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
            state,
        ))
}

pub(crate) fn playlists(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let title = l.t("common.playlists").to_string();
    let import = media_row(
        MediaRow {
            key: "playlists-import-btn".to_owned(),
            title: l.t("common.import_playlist").to_string(),
            subtitle: None,
            trailing: None,
            thumb: None,
        },
        p,
    )
    .role("button")
    .on_press(AppState::start_import_playlist);
    let out = list("playlists-view", title, p).child(import);
    if state.library.playlists.is_empty() {
        return out.child(placeholder_text(l.t("desktop.empty.playlists"), p));
    }
    state.library.playlists.iter().fold(out, |acc, pl| {
        let pl_id = pl.id;
        acc.child(
            media_row(
                MediaRow {
                    key: format!("playlists-item-{pl_id}"),
                    title: pl.name.clone(),
                    subtitle: None,
                    trailing: Some(pl.track_count.map_or_else(
                        || l.t("common.smart").to_string(),
                        |c| l.count("format.tracks", c).to_string(),
                    )),
                    thumb: None,
                },
                p,
            )
            .role("button")
            .on_press(move |s: &mut AppState| s.navigate(Route::PlaylistDetail(pl_id))),
        )
    })
}

pub(crate) fn history(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let title = l
        .t("common.listening_history")
        .arg("count", state.snapshot.pending_history_count)
        .to_string();
    if state.library.history.is_empty() {
        return list("history-view", title, p)
            .child(placeholder_text(l.t("common.nothing_played"), p));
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
                (Some(id), None) => l.t("common.track_number").arg("id", id).to_string(),
                (None, None) => l.t("common.deleted_track").to_string(),
            };
            let row = media_row(
                MediaRow {
                    key: format!("history-row-{idx}"),
                    title,
                    subtitle: track.map(|t| fmt::artists(l, &t.artists)),
                    trailing: Some(fmt::history_outcome(l, entry)),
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
        l,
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
    use claveso_core::i18n::Locale;
    use claveso_core::page_query;

    fn query(offset: i64) -> Command {
        Command::LoadHistory {
            query: page_query(Some(offset)),
        }
    }

    #[test]
    fn load_more_stops_once_the_total_is_loaded() {
        let palette = Theme::new(ThemeVariant::Dark).palette;
        assert!(load_more(Locale::En, 5, 2, "history-more", palette, query).is_some());
        assert!(load_more(Locale::En, 2, 2, "history-more", palette, query).is_none());
    }
}
