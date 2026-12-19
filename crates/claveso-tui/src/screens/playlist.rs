use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::protocol::{FavoriteKind, Id};

use super::{Action, PlaylistSlot, Row, ScreenView};
use crate::state::{AppState, Detail, Modal};

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let Detail::Playlist(detail) = &state.library.detail else {
        return ScreenView::loading(l, &l.t("common.playlist").to_string());
    };
    if detail.playlist.id != id {
        return ScreenView::loading(l, &l.t("common.playlist").to_string());
    }
    let play = |start_index: usize| {
        Action::command(Command::PlayPlaylist {
            playlist_id: id,
            start_index,
        })
    };
    let mut out = ScreenView::new(
        detail.playlist.name.clone(),
        format!(
            "{} · {}",
            l.count("format.tracks", detail.entries.len()),
            fmt::duration_i64(detail.playlist.duration_ms.unwrap_or(0))
        ),
    );
    out.rows = vec![
        Row::new(format!("▶ {}", l.t("common.play")), "", play(0)),
        Row::new(
            format!("✎ {}", l.t("common.rename")),
            "",
            Action::RenamePlaylist(id),
        )
        .playlist(id),
        Row::new(
            format!("✕ {}", l.t("common.delete")),
            "",
            Action::Modal(Modal::ConfirmDeletePlaylist(id)),
        )
        .playlist(id),
    ];
    let len = detail.entries.len();
    out.rows
        .extend(detail.entries.iter().enumerate().map(|(idx, entry)| {
            let slot = PlaylistSlot {
                playlist_id: id,
                position: idx,
                len,
            };
            match &entry.track {
                Some(track) => Row::new(
                    format!("{:>2} {}", idx + 1, track.title),
                    format!(
                        "{} · {}",
                        fmt::artists(l, &track.artists),
                        fmt::duration_ms(fmt::track_duration_ms(track))
                    ),
                    play(idx),
                )
                .track(track.id)
                .entry(slot)
                .favorite(FavoriteKind::Track, track.id, track.favorite),
                None => Row::new(
                    format!(
                        "{:>2} {}",
                        idx + 1,
                        l.t("common.track_number").arg("id", entry.track_id)
                    ),
                    l.t("common.unavailable"),
                    Action::None,
                )
                .entry(slot),
            }
        }));
    out
}
