use claveso_core::format as fmt;
use claveso_core::protocol::Id;

use super::{OverlayBody, OverlayView};
use crate::input::{KEYMAP, TERMINAL_KEYMAP};
use crate::screens::{Action, Row};
use crate::state::AppState;

pub(super) fn sign_in() -> OverlayView {
    OverlayView {
        title: " Sign In to Claveso ".to_owned(),
        hint: "[Tab] Next field  [Enter] Sign in  [Esc] Close".to_owned(),
        body: OverlayBody::SignIn,
    }
}

pub(super) fn playlist_name(state: &AppState, rename: Option<Id>) -> OverlayView {
    let (title, hint, value) = match rename {
        Some(id) => (
            " Rename Playlist ",
            "[Enter] Save  [Esc] Cancel",
            state.playlist_name(id),
        ),
        None => (
            " New Playlist ",
            "[Enter] Create  [Esc] Cancel",
            String::new(),
        ),
    };
    OverlayView {
        title: title.to_owned(),
        hint: hint.to_owned(),
        body: OverlayBody::Prompt {
            label: "Playlist name",
            value,
        },
    }
}

pub(super) fn filters(state: &AppState) -> OverlayView {
    OverlayView {
        title: " Library Filters ".to_owned(),
        hint: "[Enter] Apply  [Esc] Cancel".to_owned(),
        body: OverlayBody::Prompt {
            label: "genre:Jazz year:1974 compilation:only|exclude|any",
            value: state.library.filter.to_query_string(),
        },
    }
}

pub(super) fn genres(state: &AppState) -> OverlayView {
    let mut rows = vec![Row::new("All genres", "", Action::SelectGenre(None))];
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
        title: " Pick a Genre ".to_owned(),
        hint: "[Enter] Apply  [Esc] Cancel".to_owned(),
        body: OverlayBody::List {
            rows,
            highlight: Some(highlight),
        },
    }
}

pub(super) fn add_to_playlist(state: &AppState) -> OverlayView {
    let mut rows = vec![Row::new(
        "+ New playlist…",
        fmt::plural(state.pending_tracks.len(), "track"),
        Action::NewPlaylist,
    )];
    rows.extend(
        state
            .library
            .playlists
            .iter()
            .filter(|pl| pl.rules.is_none())
            .map(|pl| {
                Row::new(
                    pl.name.clone(),
                    pl.track_count
                        .map_or_else(String::new, |c| fmt::plural(c, "track")),
                    Action::AddPendingTo(pl.id),
                )
            }),
    );
    OverlayView::list(" Add to Playlist ", "[Enter] Add  [Esc] Cancel", rows)
}

pub(super) fn confirm_delete(state: &AppState, id: Id) -> OverlayView {
    let name = state.playlist_name(id);
    OverlayView::list(
        " Delete Playlist ",
        "This cannot be undone.",
        vec![
            Row::new(format!("Delete \"{name}\""), "", Action::ConfirmDelete),
            Row::new("Cancel", "", Action::CloseOverlay),
        ],
    )
}

pub(super) fn help() -> OverlayView {
    let mut rows: Vec<Row> = KEYMAP
        .iter()
        .map(|binding| Row::new(binding.display, binding.action.label(), Action::None))
        .collect();
    rows.push(Row::new("Esc", "Close overlay / go back", Action::None));
    rows.extend(
        TERMINAL_KEYMAP
            .iter()
            .map(|binding| Row::new(binding.display, binding.action.label(), Action::None)),
    );
    OverlayView::list(" Keyboard Shortcuts ", "[? / Esc] Close", rows)
}
