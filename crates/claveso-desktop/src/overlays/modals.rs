use claveso_core::format as fmt;
use claveso_core::protocol::Id;
use rune::{El, col, el, icon, row, text};

use crate::icons;
use crate::input::{KEYMAP, key_label};
use crate::state::AppState;
use crate::theme::{MONO_MD, Palette, TYPE_BODY, size, space};
use crate::widgets::{
    MediaRow, danger_button, media_row, modal_frame, popover_list, primary_button,
    secondary_button, text_field,
};

fn modal_actions(cancel_key: &'static str, submit: El, state: &AppState) -> El {
    row()
        .w_full()
        .justify_between()
        .child(secondary_button(
            cancel_key,
            "Cancel",
            None,
            state.palette(),
            |s: &mut AppState| s.modal = None,
        ))
        .child(submit)
}

pub(super) fn playlist_name(state: &AppState, rename: bool) -> El {
    let p = state.palette();
    let (title, submit) = if rename {
        ("Rename Playlist", "Save")
    } else {
        ("New Playlist", "Create")
    };
    modal_frame("playlist-name-modal", title, p)
        .child(
            text_field(
                &state.playlist_name,
                "playlist-name-input",
                "Playlist name",
                "Late Night Vinyl...",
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

pub(super) fn filters(state: &AppState) -> El {
    let p = state.palette();
    modal_frame("filters-modal", "Library Filters", p)
        .child(
            text_field(
                &state.filter_input,
                "filters-input",
                "Filters",
                "genre:Jazz year:1974 compilation:only",
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.filter_input)
            .on_submit(|s: &mut AppState, _| s.submit_filters()),
        )
        .child(
            text("compilation: only, exclude, or any")
                .font(TYPE_BODY)
                .color(p.soft),
        )
        .child(modal_actions(
            "filters-cancel",
            primary_button("filters-submit", "Apply", None, p, AppState::submit_filters),
            state,
        ))
}

fn genre_item(key: String, title: String, active: bool, p: Palette, genre: Option<String>) -> El {
    media_row(
        MediaRow {
            key,
            title,
            subtitle: None,
            trailing: active.then(|| "Selected".to_owned()),
            thumb: None,
        },
        p,
    )
    .role("button")
    .on_press(move |s: &mut AppState| s.select_genre(genre.clone()))
}

pub(super) fn genres(state: &AppState) -> El {
    let p = state.palette();
    let mut list = col().gap(space::XS).child(genre_item(
        "genre-item-all".to_owned(),
        "All genres".to_owned(),
        state.library.filter.genre.is_none(),
        p,
        None,
    ));
    for (index, genre) in state.library.genres.iter().enumerate() {
        list = list.child(genre_item(
            format!("genre-item-{index}"),
            genre.clone(),
            state.library.filter.genre.as_deref() == Some(genre.as_str()),
            p,
            Some(genre.clone()),
        ));
    }
    modal_frame("genres-modal", "Genre", p)
        .child(popover_list(list))
        .child(row().w_full().justify_end().child(secondary_button(
            "genres-close",
            "Close",
            None,
            p,
            |s: &mut AppState| s.modal = None,
        )))
}

pub(super) fn confirm_delete(state: &AppState, id: Id) -> El {
    let p = state.palette();
    let name = state
        .library
        .playlists
        .iter()
        .find(|pl| pl.id == id)
        .map_or("this playlist", |pl| pl.name.as_str());
    modal_frame("delete-playlist-modal", "Delete Playlist", p)
        .child(
            text(format!("Delete \"{name}\"? This cannot be undone."))
                .font(TYPE_BODY)
                .color(p.soft)
                .wrap(),
        )
        .child(modal_actions(
            "delete-playlist-cancel",
            danger_button(
                "delete-playlist-confirm",
                "Delete",
                p,
                AppState::confirm_delete_playlist,
            ),
            state,
        ))
}

pub(super) fn help(state: &AppState) -> El {
    let p = state.palette();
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
                    .child(text(action.label()).font(TYPE_BODY).color(p.fg)),
            )
        });
    modal_frame("help-modal", "Keyboard Shortcuts", p)
        .child(popover_list(
            rows.child(
                row()
                    .w_full()
                    .gap(space::LG)
                    .child(
                        el().w(space::X4 * 2.0)
                            .child(text("Esc").font(MONO_MD).color(p.accent)),
                    )
                    .child(text("Close overlay / go back").font(TYPE_BODY).color(p.fg)),
            ),
        ))
        .child(row().w_full().justify_end().child(secondary_button(
            "help-close",
            "Close",
            None,
            p,
            |s: &mut AppState| s.modal = None,
        )))
}

pub(super) fn add_to_playlist(state: &AppState) -> El {
    let p = state.palette();
    let count = state.pending_tracks.len();
    let subtitle = fmt::plural(count, "track");
    let new_row = media_row(
        MediaRow {
            key: "add-to-new-playlist".to_owned(),
            title: "New playlist…".to_owned(),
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
        .filter(|pl| pl.rules.is_none())
        .fold(col().gap(space::XS).child(new_row), |acc, pl| {
            let pl_id = pl.id;
            acc.child(
                media_row(
                    MediaRow {
                        key: format!("add-to-playlist-{pl_id}"),
                        title: pl.name.clone(),
                        subtitle: None,
                        trailing: pl.track_count.map(|c| fmt::plural(c, "track")),
                        thumb: Some(icon(&icons::PLAYLISTS, size::ICON_MD).color(p.soft)),
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.add_pending_to_playlist(pl_id)),
            )
        });
    modal_frame("add-to-playlist-modal", "Add to Playlist", p)
        .child(popover_list(list))
        .child(row().w_full().justify_end().child(secondary_button(
            "add-to-playlist-cancel",
            "Cancel",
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
    let form = &state.sign_in;
    modal_frame("signin-modal", "Sign In to Claveso", p)
        .child(
            text_field(
                &form.url,
                "signin-url",
                "Server URL",
                "http://127.0.0.1:3000",
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.sign_in.url),
        )
        .child(
            text_field(&form.user, "signin-user", "Username", "username", p)
                .on_edit(|s: &mut AppState| &mut s.sign_in.user),
        )
        .child(
            text_field(&form.pass, "signin-pass", "Password", "password", p)
                .secure()
                .on_edit(|s: &mut AppState| &mut s.sign_in.pass)
                .on_submit(|s: &mut AppState, _| s.submit_sign_in()),
        )
        .child(modal_actions(
            "signin-cancel",
            primary_button(
                "signin-submit",
                "Sign In",
                None,
                p,
                AppState::submit_sign_in,
            ),
            state,
        ))
}
