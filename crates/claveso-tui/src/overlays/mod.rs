mod modals;
mod popovers;
mod smart;

use crate::screens::Row;
use crate::state::{AppState, Modal, Overlay, Popover};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OverlayBody {
    List {
        rows: Vec<Row>,
        highlight: Option<usize>,
    },
    SignIn,
    Prompt {
        label: String,
        value: String,
    },
}

/// Everything the floating overlay box renders.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OverlayView {
    pub(crate) title: String,
    pub(crate) hint: String,
    pub(crate) body: OverlayBody,
}

impl OverlayView {
    fn list(title: impl Into<String>, hint: impl Into<String>, rows: Vec<Row>) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            body: OverlayBody::List {
                rows,
                highlight: None,
            },
        }
    }

    pub(crate) fn rows(&self) -> &[Row] {
        match &self.body {
            OverlayBody::List { rows, .. } => rows,
            OverlayBody::SignIn | OverlayBody::Prompt { .. } => &[],
        }
    }
}

pub(crate) fn view(state: &AppState) -> Option<OverlayView> {
    Some(match state.overlay()? {
        Overlay::Modal(Modal::SignIn) => modals::sign_in(state),
        Overlay::Modal(Modal::NewPlaylist) => modals::playlist_name(state, None),
        Overlay::Modal(Modal::Filters) => modals::filters(state),
        Overlay::Modal(Modal::Genres) => modals::genres(state),
        Overlay::Modal(Modal::RenamePlaylist(id)) => modals::playlist_name(state, Some(id)),
        Overlay::Modal(Modal::AddToPlaylist) => modals::add_to_playlist(state),
        Overlay::Modal(Modal::ConfirmDeletePlaylist(id)) => modals::confirm_delete(state, id),
        Overlay::Modal(Modal::SmartRules) => smart::rules(state),
        Overlay::Modal(Modal::SmartPrompt) => modals::smart_prompt(state),
        Overlay::Modal(Modal::ImportPlaylist) => modals::playlist_path(state, false),
        Overlay::Modal(Modal::ExportPlaylist(_)) => modals::playlist_path(state, true),
        Overlay::Modal(Modal::Invite) => modals::jam_invite(state),
        Overlay::Modal(Modal::Help) => modals::help(state),
        Overlay::Popover(Popover::Lyrics) => popovers::lyrics(state),
        Overlay::Popover(Popover::Queue) => popovers::queue(state),
        Overlay::Popover(Popover::Devices) => popovers::devices(state),
        Overlay::Popover(Popover::Volume) => popovers::volume(state),
        Overlay::Popover(Popover::Profile) => popovers::profile(state),
    })
}
