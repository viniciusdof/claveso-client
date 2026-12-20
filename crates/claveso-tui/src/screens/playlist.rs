use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::protocol::{FavoriteKind, Id};
use claveso_core::{Command, PlaylistExt};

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
    let smart = detail.playlist.rules.is_some();
    let read_only = detail.playlist.is_read_only();
    let mut parts = vec![
        l.count("format.tracks", detail.entries.len()).to_string(),
        fmt::duration_i64(detail.playlist.duration_ms.unwrap_or(0)),
    ];
    if smart {
        parts.insert(0, l.t("common.smart").to_string());
    }
    if read_only {
        parts.push(l.t("common.read_only").to_string());
        if let Some(path) = &detail.playlist.source_path {
            parts.push(path.clone());
        }
    }
    let subtitle = parts.join(" · ");
    let mut out = ScreenView::new(detail.playlist.name.clone(), subtitle);
    out.rows = vec![
        Row::new(format!("▶ {}", l.t("common.play")), "", play(0)),
        export_row(l, id),
    ];
    if smart && !read_only {
        out.rows.push(Row::new(
            format!("✎ {}", l.t("common.smart_edit")),
            "",
            Action::Smart(crate::state::SmartAction::Edit(id)),
        ));
    }
    if !read_only {
        out.rows.extend([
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
        ]);
    }
    let len = detail.entries.len();
    out.rows
        .extend(detail.entries.iter().enumerate().map(|(idx, entry)| {
            let slot = PlaylistSlot {
                playlist_id: id,
                position: idx,
                len,
            };
            if let Some(track) = &entry.track {
                let row = Row::new(
                    format!("{:>2} {}", idx + 1, track.title),
                    format!(
                        "{} · {}",
                        fmt::artists(l, &track.artists),
                        fmt::duration_ms(fmt::track_duration_ms(track))
                    ),
                    play(idx),
                )
                .track(track.id)
                .favorite(FavoriteKind::Track, track.id, track.favorite);
                if smart || read_only {
                    row
                } else {
                    row.entry(slot)
                }
            } else {
                let row = Row::new(
                    format!(
                        "{:>2} {}",
                        idx + 1,
                        l.t("common.track_number").arg("id", entry.track_id)
                    ),
                    l.t("common.unavailable"),
                    Action::None,
                );
                if smart || read_only {
                    row
                } else {
                    row.entry(slot)
                }
            }
        }));
    out
}

fn export_row(l: Locale, id: Id) -> Row {
    Row::new(
        format!("⇩ {}", l.t("common.export_playlist")),
        "",
        Action::Modal(Modal::ExportPlaylist(id)),
    )
}
