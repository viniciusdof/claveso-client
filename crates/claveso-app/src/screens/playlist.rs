use claveso_core::Command;
use claveso_core::protocol::Id;
use rune::{El, col, row, text};

use crate::icons;
use crate::state::{AppState, Detail, Modal};
use crate::theme::{TYPE_CAPTION, space};
use crate::widgets::{
    MediaRow, PlaylistSlot, TrackRow, media_row, page_title, placeholder_text, primary_button,
    secondary_button, track_row,
};
use claveso_core::format as fmt;

pub(crate) fn view(state: &AppState, id: Id) -> El {
    let p = state.palette();
    let Detail::Playlist(detail) = &state.library.detail else {
        return placeholder_text("Loading playlist...", p);
    };
    if detail.playlist.id != id {
        return placeholder_text("Loading playlist...", p);
    }
    let pl_id = detail.playlist.id;
    let play = move |start_index: usize| {
        move |s: &mut AppState| {
            s.dispatch(Command::PlayPlaylist {
                playlist_id: pl_id,
                start_index,
            });
        }
    };
    let meta = format!(
        "{} · {}",
        fmt::plural(detail.entries.len(), "track"),
        fmt::duration_ms(
            detail
                .playlist
                .duration_ms
                .unwrap_or(0)
                .max(0)
                .cast_unsigned()
        )
    );
    let header = col()
        .gap(space::MD)
        .child(page_title(detail.playlist.name.clone(), p))
        .child(text(meta).font(TYPE_CAPTION).color(p.soft))
        .child(
            row()
                .gap(space::MD)
                .center_y()
                .child(primary_button(
                    "playlist-play-btn",
                    "Play",
                    Some(&icons::PLAY),
                    p,
                    play(0),
                ))
                .child(secondary_button(
                    "playlist-rename-btn",
                    "Rename",
                    Some(&icons::PENCIL),
                    p,
                    move |s: &mut AppState| s.start_rename_playlist(pl_id),
                ))
                .child(secondary_button(
                    "playlist-delete-btn",
                    "Delete",
                    Some(&icons::TRASH),
                    p,
                    move |s: &mut AppState| s.open_modal(Modal::ConfirmDeletePlaylist(pl_id)),
                )),
        );
    let len = detail.entries.len();

    detail.entries.iter().enumerate().fold(
        col()
            .key("playlist-detail-view")
            .w_full()
            .gap(space::XS)
            .child(header),
        |acc, (idx, entry)| {
            let key = format!("pl-entry-{idx}");
            let row_el = match &entry.track {
                Some(track) => track_row(
                    state,
                    TrackRow {
                        key,
                        track,
                        number: Some(idx),
                        show_cover: true,
                        show_spec: false,
                        entry: Some(PlaylistSlot {
                            playlist_id: pl_id,
                            position: idx,
                            len,
                        }),
                    },
                    play(idx),
                ),
                None => media_row(
                    MediaRow {
                        key,
                        title: format!("Track #{}", entry.track_id),
                        subtitle: None,
                        trailing: None,
                        thumb: None,
                    },
                    p,
                )
                .role("button")
                .on_press(play(idx)),
            };
            acc.child(row_el)
        },
    )
}
