use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::protocol::{Album, AlbumDetail, ArtistRef, FavoriteKind, Id, Track};

use super::{Action, Row, ScreenView};
use crate::state::{AppState, Detail, Route};

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let Detail::Album(detail) = &state.library.detail else {
        return ScreenView::loading(l, &l.t("common.album").to_string());
    };
    if detail.album.id != id {
        return ScreenView::loading(l, &l.t("common.album").to_string());
    }
    let album = &detail.album;
    let mut out = ScreenView::new(
        album.title.clone(),
        [
            fmt::artists(l, &album.artists),
            album
                .release_date
                .clone()
                .unwrap_or_else(|| l.t("common.unknown_date").to_string()),
            l.count("format.tracks", detail.tracks.len()).to_string(),
            fmt::duration_i64(album.duration_ms),
        ]
        .join(" · "),
    );
    out.filterable = true;
    if let Some(genres) = detail.tracks.first().map(|t| &t.genres)
        && !genres.is_empty()
    {
        out.intro = Some(format!("{}: {}", l.t("common.genres"), genres.join(", ")));
    }

    out.rows = actions(l, album, detail.tracks.iter().map(|t| t.id).collect());
    out.rows.extend(tracks(state, detail));
    out.rows
        .extend(contributors(detail).into_iter().map(|artist| {
            Row::new(
                artist.name.clone(),
                "",
                Action::Go(Route::ArtistDetail(artist.id)),
            )
        }));
    out
}

fn actions(l: Locale, album: &Album, track_ids: Vec<Id>) -> Vec<Row> {
    let id = album.id;
    vec![
        Row::new(
            format!("▶ {}", l.t("common.play")),
            "",
            Action::command(Command::PlayAlbum {
                album_id: id,
                start_index: 0,
            }),
        )
        .favorite(FavoriteKind::Album, id, album.favorite),
        Row::new(
            format!("⤮ {}", l.t("common.shuffle")),
            "",
            Action::Commands(vec![
                Command::PlayAlbum {
                    album_id: id,
                    start_index: 0,
                },
                Command::SetShuffle { enabled: true },
            ]),
        ),
        Row::new(
            format!("+ {}", l.t("common.add_album_to_playlist")),
            "",
            Action::AddToPlaylist(track_ids.clone()),
        ),
        Row::new(
            format!("≡ {}", l.t("common.add_album_to_queue")),
            "",
            Action::command(Command::Enqueue { tracks: track_ids }),
        ),
    ]
}

fn tracks(state: &AppState, detail: &AlbumDetail) -> Vec<Row> {
    let l = state.snapshot.ui.locale();
    let needle = state.page_filter.trim().to_lowercase();
    let rows: Vec<Row> = detail
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| matches_filter(track, &needle))
        .map(|(idx, track)| {
            let number = if state.current_track_id() == Some(track.id) {
                " ▸".to_owned()
            } else {
                let number = track
                    .track_number
                    .and_then(|number| usize::try_from(number).ok())
                    .unwrap_or(idx + 1);
                format!("{number:>2}")
            };
            let mut parts = Vec::with_capacity(4);
            if let Some(position) = fmt::track_position(l, track) {
                parts.push(position);
            }
            parts.push(fmt::artists(l, &track.artists));
            parts.push(fmt::duration_ms(fmt::track_duration_ms(track)));
            parts.push(fmt::audio_spec(track));
            Row::new(
                format!("{number} {}", track.title),
                parts.join(" · "),
                Action::command(Command::PlayAlbum {
                    album_id: detail.album.id,
                    start_index: idx,
                }),
            )
            .track(track.id)
            .favorite(FavoriteKind::Track, track.id, track.favorite)
        })
        .collect();
    if rows.is_empty() {
        return vec![Row::new(l.t("common.no_matching_tracks"), "", Action::None)];
    }
    rows
}

pub(crate) fn matches_filter(track: &Track, needle: &str) -> bool {
    needle.is_empty()
        || track.title.to_lowercase().contains(needle)
        || track
            .artists
            .iter()
            .any(|a| a.name.to_lowercase().contains(needle))
}

fn contributors(detail: &AlbumDetail) -> Vec<&ArtistRef> {
    let mut out: Vec<&ArtistRef> = Vec::new();
    for artist in detail
        .album
        .artists
        .iter()
        .chain(detail.tracks.iter().flat_map(|t| &t.artists))
    {
        if !out.iter().any(|a| a.id == artist.id) {
            out.push(artist);
        }
    }
    out
}
