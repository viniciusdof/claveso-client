mod modals;
mod popovers;
mod smart;

use rune::{El, el};

use crate::state::{AppState, Modal, Popover};

fn full_layer(key: &'static str) -> El {
    el().key(key)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub(crate) fn view(state: &AppState) -> Option<El> {
    if let Some(modal) = state.modal {
        let (key, content) = match modal {
            Modal::SignIn => ("signin-backdrop", modals::sign_in(state)),
            Modal::NewPlaylist => (
                "playlist-name-backdrop",
                modals::playlist_name(state, false),
            ),
            Modal::RenamePlaylist(_) => {
                ("playlist-name-backdrop", modals::playlist_name(state, true))
            }
            Modal::ConfirmDeletePlaylist(id) => (
                "delete-playlist-backdrop",
                modals::confirm_delete(state, id),
            ),
            Modal::AddToPlaylist => ("add-to-playlist-backdrop", modals::add_to_playlist(state)),
            Modal::Filters => ("filters-backdrop", modals::filters(state)),
            Modal::Genres => ("genres-backdrop", modals::genres(state)),
            Modal::SmartRules => ("smart-backdrop", smart::view(state)),
            Modal::ImportPlaylist => (
                "playlist-path-backdrop",
                modals::playlist_path(state, false),
            ),
            Modal::ExportPlaylist(_) => {
                ("playlist-path-backdrop", modals::playlist_path(state, true))
            }
            Modal::Invite => ("jam-invite-backdrop", modals::jam_invite(state)),
            Modal::Help => ("help-backdrop", modals::help(state)),
        };
        return Some(
            full_layer(key)
                .center()
                .fill(state.palette().bg.alpha(0.65))
                .child(content),
        );
    }
    let content = match state.popover? {
        Popover::Profile => popovers::profile(state),
        Popover::Devices => popovers::devices(state),
        Popover::Volume => popovers::volume(state),
        Popover::Queue => popovers::queue(state),
        Popover::Lyrics => popovers::lyrics(state),
    };
    Some(
        full_layer("popover-layer")
            .child(full_layer("popover-backdrop").on_press(|s: &mut AppState| s.popover = None))
            .child(content),
    )
}
