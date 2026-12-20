use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::page_query;
use claveso_core::protocol::FavoriteKind;

use super::{Action, Row, ScreenView, play_track};
use crate::state::{AppState, Modal, Route};

pub(crate) fn empty(mut view: ScreenView, placeholder: &str) -> ScreenView {
    if view.rows.is_empty() {
        view.intro = Some(placeholder.to_owned());
    }
    view
}

pub(crate) fn load_more(
    l: Locale,
    total: i64,
    cursor: i64,
    query: impl Fn(i64) -> Command + 'static,
) -> Option<Row> {
    if total <= cursor {
        return None;
    }
    Some(Row::new(
        format!("{}…", l.t("common.load_more")),
        l.t("common.remaining").arg("count", total - cursor),
        Action::command(query(cursor)),
    ))
}

pub(crate) fn albums(state: &AppState) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let mut out = ScreenView::new(
        l.t("common.albums"),
        format!(
            "{}{}",
            l.count("format.albums", state.library.albums_total),
            filter_note(l, &state.library.filter)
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
                    fmt::artists(l, &album.artists),
                    l.count("format.tracks", album.track_count)
                ),
                Action::Go(Route::AlbumDetail(album.id)),
            )
            .favorite(FavoriteKind::Album, album.id, album.favorite)
        })
        .collect();
    empty(out, &l.t("common.no_albums").to_string())
}

pub(crate) fn artists(state: &AppState) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let mut out = ScreenView::new(
        l.t("common.artists"),
        format!(
            "{}{}",
            l.count("format.artists", state.library.artists_total),
            filter_note(l, &state.library.filter)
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
    empty(out, &l.t("common.no_artists").to_string())
}

pub(crate) fn filter_note(l: Locale, filter: &claveso_core::LibraryFilter) -> String {
    let mut parts = Vec::new();
    if filter.favorites_only {
        parts.push(l.t("common.favorites").to_string());
    }
    if filter.sort != claveso_core::protocol::AlbumSort::Title {
        parts.push(
            l.t("common.sort_by")
                .arg("sort", sort_label(l, filter.sort))
                .to_string(),
        );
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

fn sort_label(l: Locale, sort: claveso_core::protocol::AlbumSort) -> String {
    let label = match sort {
        claveso_core::protocol::AlbumSort::Title => l.t("common.sort.title"),
        claveso_core::protocol::AlbumSort::Artist => l.t("common.sort.artist"),
        claveso_core::protocol::AlbumSort::ReleaseDate => l.t("common.sort.release_date"),
        claveso_core::protocol::AlbumSort::Added => l.t("common.sort.added"),
        claveso_core::protocol::AlbumSort::Random => l.t("common.sort.random"),
    };
    label.into()
}

pub(crate) fn playlists(state: &AppState) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let mut out = ScreenView::new(
        l.t("common.playlists"),
        l.count("format.playlists", state.library.playlists_total),
    );
    out.rows = state
        .library
        .playlists
        .iter()
        .map(|pl| {
            let count = pl.track_count.map_or_else(
                || l.t("common.smart").to_string(),
                |c| l.count("format.tracks", c).to_string(),
            );
            Row::new(
                pl.name.clone(),
                count,
                Action::Go(Route::PlaylistDetail(pl.id)),
            )
            .playlist(pl.id)
        })
        .collect();
    let new_smart = Row::new(
        format!("+ {}", l.t("common.smart_new")),
        "",
        Action::Smart(crate::state::SmartAction::New),
    );
    let mut out = empty(out, &l.t("tui.empty.playlists").to_string());
    out.rows.push(new_smart);
    out.rows.push(Row::new(
        format!("⇪ {}", l.t("common.import_playlist")),
        "",
        Action::Modal(Modal::ImportPlaylist),
    ));
    out
}

pub(crate) fn history(state: &AppState) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let mut out = ScreenView::new(
        l.t("common.listening_history")
            .arg("count", state.snapshot.pending_history_count),
        l.count("format.listens", state.library.history_total),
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
                (Some(id), None) => l.t("common.track_number").arg("id", id).to_string(),
                (None, None) => l.t("common.deleted_track").to_string(),
            };
            let desc = match track {
                Some(t) => format!(
                    "{} · {}",
                    fmt::artists(l, &t.artists),
                    fmt::history_outcome(l, entry)
                ),
                None => fmt::history_outcome(l, entry),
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
        l,
        state.library.history_total,
        state.library.history_cursor,
        |offset| Command::LoadHistory {
            query: page_query(Some(offset)),
        },
    ) {
        out.rows.push(more);
    }
    empty(out, &l.t("common.nothing_played").to_string())
}

#[cfg(test)]
mod tests {
    use super::load_more;
    use claveso_core::Command;
    use claveso_core::i18n::Locale;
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
            load_more(Locale::En, 5, 2, query).map(|row| row.desc),
            Some("3 remaining".to_owned())
        );
        assert!(load_more(Locale::En, 2, 2, query).is_none());
    }
}
