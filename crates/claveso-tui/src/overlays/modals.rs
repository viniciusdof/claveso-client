use claveso_core::PlaylistExt;
use claveso_core::format as fmt;
use claveso_core::protocol::Id;

use super::{OverlayBody, OverlayView};
use crate::input::{KEYMAP, TERMINAL_KEYMAP};
use crate::screens::{Action, Row};
use crate::state::AppState;

pub(super) fn sign_in(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    OverlayView {
        title: format!(" {} ", l.t("common.sign_in_title")),
        hint: format!(
            "[Tab] {}  [Enter] {}  [Esc] {}",
            l.t("tui.hint.next_field"),
            l.t("common.sign_in"),
            l.t("common.close")
        ),
        body: OverlayBody::SignIn,
    }
}

pub(super) fn playlist_name(state: &AppState, rename: Option<Id>) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let (title, action, value) = match rename {
        Some(id) => (
            l.t("common.rename_playlist"),
            l.t("common.save"),
            state.playlist_name(id),
        ),
        None => (
            l.t("common.new_playlist"),
            l.t("common.create"),
            String::new(),
        ),
    };
    OverlayView {
        title: format!(" {title} "),
        hint: format!("[Enter] {action}  [Esc] {}", l.t("common.cancel")),
        body: OverlayBody::Prompt {
            label: l.t("common.playlist_name").to_string(),
            value,
        },
    }
}

pub(super) fn filters(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    OverlayView {
        title: format!(" {} ", l.t("common.library_filters")),
        hint: format!(
            "[Enter] {}  [Esc] {}",
            l.t("common.apply"),
            l.t("common.cancel")
        ),
        body: OverlayBody::Prompt {
            label: "genre:Jazz year:1974 compilation:only|exclude|any".to_owned(),
            value: state.library.filter.to_query_string(),
        },
    }
}

pub(super) fn smart_prompt(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let (label_key, value) = state.smart_prompt_field();
    OverlayView {
        title: format!(" {} ", l.t("common.smart")),
        hint: format!(
            "[Enter] {}  [Esc] {}",
            l.t("common.save"),
            l.t("common.cancel")
        ),
        body: OverlayBody::Prompt {
            label: l.t(label_key).to_string(),
            value,
        },
    }
}

pub(super) fn playlist_path(state: &AppState, export: bool) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let title = if export {
        l.t("common.export_playlist")
    } else {
        l.t("common.import_playlist")
    };
    OverlayView {
        title: format!(" {title} "),
        hint: format!(
            "[Enter] {}  [Esc] {}",
            l.t("common.save"),
            l.t("common.cancel")
        ),
        body: OverlayBody::Prompt {
            label: l.t("common.playlist_path").to_string(),
            value: String::new(),
        },
    }
}

pub(super) fn jam_invite(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let role = fmt::member_role(l, state.invite_role);
    OverlayView {
        title: format!(" {} ", l.t("common.jam_invite")),
        hint: format!(
            "[Enter] {}  [Tab] {}: {}  [Esc] {}",
            l.t("common.jam_invite"),
            l.t("common.jam_role"),
            role,
            l.t("common.cancel")
        ),
        body: OverlayBody::Prompt {
            label: l.t("common.jam_username").to_string(),
            value: String::new(),
        },
    }
}

pub(super) fn genres(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let mut rows = vec![Row::new(
        l.t("common.all_genres"),
        "",
        Action::SelectGenre(None),
    )];
    rows.extend(
        state
            .library
            .genres
            .iter()
            .map(|genre| Row::new(genre.clone(), "", Action::SelectGenre(Some(genre.clone())))),
    );
    let highlight = state.library.filter.genre.as_ref().map_or(0, |current| {
        state
            .library
            .genres
            .iter()
            .position(|genre| genre == current)
            .map_or(0, |index| index + 1)
    });
    OverlayView {
        title: format!(" {} ", l.t("common.pick_genre")),
        hint: format!(
            "[Enter] {}  [Esc] {}",
            l.t("common.apply"),
            l.t("common.cancel")
        ),
        body: OverlayBody::List {
            rows,
            highlight: Some(highlight),
        },
    }
}

pub(super) fn add_to_playlist(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let mut rows = vec![Row::new(
        format!("+ {}…", l.t("common.new_playlist")),
        l.count("format.tracks", state.pending_tracks.len()),
        Action::NewPlaylist,
    )];
    rows.extend(
        state
            .library
            .playlists
            .iter()
            .filter(|pl| pl.rules.is_none() && !pl.is_read_only())
            .map(|pl| {
                Row::new(
                    pl.name.clone(),
                    pl.track_count
                        .map_or_else(String::new, |c| l.count("format.tracks", c).to_string()),
                    Action::AddPendingTo(pl.id),
                )
            }),
    );
    OverlayView::list(
        format!(" {} ", l.t("common.add_to_playlist")),
        format!(
            "[Enter] {}  [Esc] {}",
            l.t("common.add"),
            l.t("common.cancel")
        ),
        rows,
    )
}

pub(super) fn confirm_delete(state: &AppState, id: Id) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let name = state.playlist_name(id);
    OverlayView::list(
        format!(" {} ", l.t("common.delete_playlist")),
        l.t("common.cannot_undo"),
        vec![
            Row::new(
                l.t("common.delete_named").arg("name", name),
                "",
                Action::ConfirmDelete,
            ),
            Row::new(l.t("common.cancel"), "", Action::CloseOverlay),
        ],
    )
}

pub(super) fn help(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let mut rows: Vec<Row> = KEYMAP
        .iter()
        .map(|binding| Row::new(binding.display, binding.action.label(l), Action::None))
        .collect();
    rows.push(Row::new(
        "Esc",
        l.t("common.keys.close_overlay"),
        Action::None,
    ));
    rows.extend(
        TERMINAL_KEYMAP
            .iter()
            .map(|binding| Row::new(binding.display, binding.action.label(l), Action::None)),
    );
    OverlayView::list(
        format!(" {} ", l.t("common.keyboard_shortcuts")),
        format!("[? / Esc] {}", l.t("common.close")),
        rows,
    )
}
