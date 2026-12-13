use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::protocol::{FavoriteKind, Id};

use super::{Action, PlaylistSlot, Row, ScreenView};
use crate::state::{AppState, Detail, Modal};

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let Detail::Playlist(detail) = &state.library.detail else {
        return ScreenView::loading("Playlist");
    };
    if detail.playlist.id != id {
        return ScreenView::loading("Playlist");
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
            fmt::plural(detail.entries.len(), "track"),
            fmt::duration_i64(detail.playlist.duration_ms.unwrap_or(0))
        ),
    );
    out.rows = vec![
        Row::new("▶ Play", "", play(0)),
        Row::new("✎ Rename", "", Action::RenamePlaylist(id)).playlist(id),
        Row::new(
            "✕ Delete",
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
                        fmt::artists(&track.artists),
                        fmt::duration_ms(fmt::track_duration_ms(track))
                    ),
                    play(idx),
                )
                .track(track.id)
                .entry(slot)
                .favorite(FavoriteKind::Track, track.id, track.favorite),
                None => Row::new(
                    format!("{:>2} Track #{}", idx + 1, entry.track_id),
                    "Unavailable",
                    Action::None,
                )
                .entry(slot),
            }
        }));
    out
}
