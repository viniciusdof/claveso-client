use claveso_core::PlaylistExt;
use claveso_core::format as fmt;
use claveso_core::protocol::Id;
use rune::{El, col, el, icon, row, text};

use crate::icons;
use crate::input::{KEYMAP, key_label};
use crate::state::AppState;
use crate::theme::{MONO_MD, TYPE_BODY, size, space};
use crate::widgets::{
    MediaRow, chip, danger_button, media_row, modal_frame, popover_list, primary_button,
    secondary_button, text_field,
};

fn modal_actions(cancel_key: &'static str, submit: El, state: &AppState) -> El {
    row()
        .w_full()
        .justify_between()
        .child(secondary_button(
            cancel_key,
            state.locale().t("common.cancel"),
            None,
            state.palette(),
            |s: &mut AppState| s.modal = None,
        ))
        .child(submit)
}

pub(super) fn playlist_name(state: &AppState, rename: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    let (title, submit) = if rename {
        (l.t("common.rename_playlist"), l.t("common.save"))
    } else {
        (l.t("common.new_playlist"), l.t("common.create"))
    };
    let mut modal = modal_frame("playlist-name-modal", title, p);
    if !rename && state.pending_tracks.is_empty() {
        modal = modal.child(super::smart::type_selector(state, false));
    }
    modal
        .child(
            text_field(
                &state.playlist_name,
                "playlist-name-input",
                l.t("common.playlist_name"),
                l.t("common.playlist_name_placeholder"),
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.playlist_name)
            .on_submit(|s: &mut AppState, _| s.submit_playlist_name()),
        )
        .child(modal_actions(
            "playlist-name-cancel",
            primary_button(
                "playlist-name-submit",
                submit,
                None,
                p,
                AppState::submit_playlist_name,
            ),
            state,
        ))
}

pub(super) fn playlist_path(state: &AppState, export: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    let title = if export {
        l.t("common.export_playlist")
    } else {
        l.t("common.import_playlist")
    };
    modal_frame("playlist-path-modal", title, p)
        .child(
            text_field(
                &state.playlist_path,
                "playlist-path-input",
                l.t("common.playlist_path"),
                "/path/to/playlist.m3u8",
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.playlist_path)
            .on_submit(|s: &mut AppState, _| s.submit_playlist_path()),
        )
        .child(modal_actions(
            "playlist-path-cancel",
            primary_button(
                "playlist-path-submit",
                l.t("common.save"),
                None,
                p,
                AppState::submit_playlist_path,
            ),
            state,
        ))
}

pub(super) fn jam_invite(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let role = fmt::member_role(l, state.invite_role);
    modal_frame("jam-invite-modal", l.t("common.jam_invite"), p)
        .child(
            text_field(
                &state.invite_username,
                "jam-invite-username",
                l.t("common.jam_username"),
                l.t("common.username_placeholder"),
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.invite_username)
            .on_submit(|s: &mut AppState, _| s.submit_invite()),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text(l.t("common.jam_role").to_string())
                        .font(TYPE_BODY)
                        .color(p.soft),
                )
                .child(chip(
                    "jam-invite-role",
                    role.clone(),
                    true,
                    p,
                    AppState::cycle_invite_role,
                )),
        )
        .child(modal_actions(
            "jam-invite-cancel",
            primary_button(
                "jam-invite-submit",
                l.t("common.jam_invite"),
                None,
                p,
                AppState::submit_invite,
            ),
            state,
        ))
}

pub(super) fn filters(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    modal_frame("filters-modal", l.t("common.library_filters"), p)
        .child(
            text_field(
                &state.filter_input,
                "filters-input",
                l.t("common.filters"),
                "genre:Jazz year:1974 compilation:only",
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.filter_input)
            .on_submit(|s: &mut AppState, _| s.submit_filters()),
        )
        .child(
            text(l.t("desktop.filters.compilation_hint").to_string())
                .font(TYPE_BODY)
                .color(p.soft),
        )
        .child(modal_actions(
            "filters-cancel",
            primary_button(
                "filters-submit",
                l.t("common.apply"),
                None,
                p,
                AppState::submit_filters,
            ),
            state,
        ))
}

fn genre_item(
    state: &AppState,
    key: String,
    title: String,
    active: bool,
    genre: Option<String>,
) -> El {
    let p = state.palette();
    media_row(
        MediaRow {
            key,
            title,
            subtitle: None,
            trailing: active.then(|| state.locale().t("common.selected").to_string()),
            thumb: None,
        },
        p,
    )
    .role("button")
    .on_press(move |s: &mut AppState| s.select_genre(genre.clone()))
}

pub(super) fn genres(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let mut list = col().gap(space::XS).child(genre_item(
        state,
        "genre-item-all".to_owned(),
        l.t("common.all_genres").to_string(),
        state.library.filter.genre.is_none(),
        None,
    ));
    for (index, genre) in state.library.genres.iter().enumerate() {
        list = list.child(genre_item(
            state,
            format!("genre-item-{index}"),
            genre.clone(),
            state.library.filter.genre.as_deref() == Some(genre.as_str()),
            Some(genre.clone()),
        ));
    }
    modal_frame("genres-modal", l.t("common.genre"), p)
        .child(popover_list(list))
        .child(row().w_full().justify_end().child(secondary_button(
            "genres-close",
            l.t("common.close"),
            None,
            p,
            |s: &mut AppState| s.modal = None,
        )))
}

pub(super) fn confirm_delete(state: &AppState, id: Id) -> El {
    let p = state.palette();
    let l = state.locale();
    let name = state
        .library
        .playlists
        .iter()
        .find(|pl| pl.id == id)
        .map_or_else(
            || l.t("desktop.delete.this_playlist").to_string(),
            |pl| pl.name.clone(),
        );
    modal_frame("delete-playlist-modal", l.t("common.delete_playlist"), p)
        .child(
            text(l.t("desktop.delete.confirm").arg("name", name).to_string())
                .font(TYPE_BODY)
                .color(p.soft)
                .wrap(),
        )
        .child(modal_actions(
            "delete-playlist-cancel",
            danger_button(
                "delete-playlist-confirm",
                l.t("common.delete"),
                p,
                AppState::confirm_delete_playlist,
            ),
            state,
        ))
}

pub(super) fn help(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let rows = KEYMAP
        .iter()
        .fold(col().gap(space::SM), |acc, (key, action)| {
            acc.child(
                row()
                    .w_full()
                    .gap(space::LG)
                    .center_y()
                    .child(
                        el().w(space::X4 * 2.0)
                            .child(text(key_label(key)).font(MONO_MD).color(p.accent)),
                    )
                    .child(text(action.label(l)).font(TYPE_BODY).color(p.fg)),
            )
        });
    modal_frame("help-modal", l.t("common.keyboard_shortcuts"), p)
        .child(popover_list(
            rows.child(
                row()
                    .w_full()
                    .gap(space::LG)
                    .child(
                        el().w(space::X4 * 2.0)
                            .child(text("Esc").font(MONO_MD).color(p.accent)),
                    )
                    .child(
                        text(l.t("common.keys.close_overlay").to_string())
                            .font(TYPE_BODY)
                            .color(p.fg),
                    ),
            ),
        ))
        .child(row().w_full().justify_end().child(secondary_button(
            "help-close",
            l.t("common.close"),
            None,
            p,
            |s: &mut AppState| s.modal = None,
        )))
}

pub(super) fn add_to_playlist(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let count = state.pending_tracks.len();
    let subtitle = l.count("format.tracks", count).to_string();
    let new_row = media_row(
        MediaRow {
            key: "add-to-new-playlist".to_owned(),
            title: format!("{}…", l.t("common.new_playlist")),
            subtitle: Some(subtitle),
            trailing: None,
            thumb: Some(icon(&icons::PLUS, size::ICON_MD).color(p.accent)),
        },
        p,
    )
    .role("button")
    .on_press(|s: &mut AppState| {
        let tracks = std::mem::take(&mut s.pending_tracks);
        s.start_new_playlist(tracks);
    });
    let list = state
        .library
        .playlists
        .iter()
        .filter(|pl| pl.rules.is_none() && !pl.is_read_only())
        .fold(col().gap(space::XS).child(new_row), |acc, pl| {
            let pl_id = pl.id;
            acc.child(
                media_row(
                    MediaRow {
                        key: format!("add-to-playlist-{pl_id}"),
                        title: pl.name.clone(),
                        subtitle: None,
                        trailing: pl
                            .track_count
                            .map(|c| l.count("format.tracks", c).to_string()),
                        thumb: Some(icon(&icons::PLAYLISTS, size::ICON_MD).color(p.soft)),
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.add_pending_to_playlist(pl_id)),
            )
        });
    modal_frame("add-to-playlist-modal", l.t("common.add_to_playlist"), p)
        .child(popover_list(list))
        .child(row().w_full().justify_end().child(secondary_button(
            "add-to-playlist-cancel",
            l.t("common.cancel"),
            None,
            p,
            |s: &mut AppState| {
                s.pending_tracks.clear();
                s.modal = None;
            },
        )))
}

pub(super) fn sign_in(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let form = &state.sign_in;
    modal_frame("signin-modal", l.t("common.sign_in_title"), p)
        .child(
            text_field(
                &form.url,
                "signin-url",
                l.t("common.server_url"),
                "http://127.0.0.1:3000",
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.sign_in.url),
        )
        .child(
            text_field(
                &form.user,
                "signin-user",
                l.t("common.username"),
                l.t("common.username_placeholder"),
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.sign_in.user),
        )
        .child(
            text_field(
                &form.pass,
                "signin-pass",
                l.t("common.password"),
                l.t("common.password_placeholder"),
                p,
            )
            .secure()
            .on_edit(|s: &mut AppState| &mut s.sign_in.pass)
            .on_submit(|s: &mut AppState, _| s.submit_sign_in()),
        )
        .child(modal_actions(
            "signin-cancel",
            primary_button(
                "signin-submit",
                l.t("common.sign_in"),
                None,
                p,
                AppState::submit_sign_in,
            ),
            state,
        ))
}
