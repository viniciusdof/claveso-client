use claveso_core::protocol::{Id, PlaylistDetail};
use claveso_core::{Command, PlaylistExt};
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
    let l = state.locale();
    let detail = match &state.library.detail {
        Detail::Playlist(detail) if detail.playlist.id == id => detail,
        _ => {
            return placeholder_text(
                l.t("common.loading")
                    .arg("what", l.t("common.playlist").to_string().to_lowercase()),
                p,
            );
        }
    };
    let pl_id = detail.playlist.id;
    let len = detail.entries.len();
    let smart = detail.playlist.rules.is_some();
    let read_only = detail.playlist.is_read_only();

    detail.entries.iter().enumerate().fold(
        col()
            .key("playlist-detail-view")
            .w_full()
            .gap(space::XS)
            .child(header(state, detail)),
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
                        entry: (!smart && !read_only).then_some(PlaylistSlot {
                            playlist_id: pl_id,
                            position: idx,
                            len,
                        }),
                    },
                    play(pl_id, idx),
                ),
                None => media_row(
                    MediaRow {
                        key,
                        title: l
                            .t("common.track_number")
                            .arg("id", entry.track_id)
                            .to_string(),
                        subtitle: None,
                        trailing: None,
                        thumb: None,
                    },
                    p,
                )
                .role("button")
                .on_press(play(pl_id, idx)),
            };
            acc.child(row_el)
        },
    )
}

fn play(playlist_id: Id, start_index: usize) -> impl Fn(&mut AppState) + 'static {
    move |s: &mut AppState| {
        s.dispatch(Command::PlayPlaylist {
            playlist_id,
            start_index,
        });
    }
}

fn header(state: &AppState, detail: &PlaylistDetail) -> El {
    let p = state.palette();
    let l = state.locale();
    let pl_id = detail.playlist.id;
    let smart = detail.playlist.rules.is_some();
    let read_only = detail.playlist.is_read_only();
    let mut meta = format!(
        "{} · {}",
        l.count("format.tracks", detail.entries.len()),
        fmt::duration_ms(
            detail
                .playlist
                .duration_ms
                .unwrap_or(0)
                .max(0)
                .cast_unsigned()
        )
    );
    if smart {
        meta = format!("{} · {meta}", l.t("common.smart"));
    }
    if read_only {
        meta = format!("{} · {meta}", l.t("common.read_only"));
        if let Some(path) = &detail.playlist.source_path {
            meta = format!("{meta} · {path}");
        }
    }
    let mut buttons = row()
        .gap(space::MD)
        .center_y()
        .child(primary_button(
            "playlist-play-btn",
            l.t("common.play"),
            Some(&icons::PLAY),
            p,
            play(pl_id, 0),
        ))
        .child(secondary_button(
            "playlist-export-btn",
            l.t("common.export"),
            None,
            p,
            move |s: &mut AppState| s.start_export_playlist(pl_id),
        ));
    if !read_only {
        if smart {
            buttons = buttons.child(secondary_button(
                "playlist-edit-rules-btn",
                l.t("common.smart_edit"),
                Some(&icons::PENCIL),
                p,
                move |s: &mut AppState| s.start_edit_smart_rules(pl_id),
            ));
        }
        buttons = buttons
            .child(secondary_button(
                "playlist-rename-btn",
                l.t("common.rename"),
                Some(&icons::PENCIL),
                p,
                move |s: &mut AppState| s.start_rename_playlist(pl_id),
            ))
            .child(secondary_button(
                "playlist-delete-btn",
                l.t("common.delete"),
                Some(&icons::TRASH),
                p,
                move |s: &mut AppState| s.open_modal(Modal::ConfirmDeletePlaylist(pl_id)),
            ));
    }
    col()
        .gap(space::MD)
        .child(page_title(detail.playlist.name.clone(), p))
        .child(text(meta).font(TYPE_CAPTION).color(p.soft))
        .child(buttons)
}
