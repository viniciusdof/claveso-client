use claveso_core::protocol::{Id, MemberRole, SearchQuery};
use std::path::{Path, PathBuf};

use claveso_core::{Command, SecretString};

use super::{AppState, Banner, Focus, Modal, Route, SEARCH_LIMIT};

/// Raw values of the sign-in inputs at submit time.
pub(crate) struct SignInForm {
    pub(crate) url: String,
    pub(crate) user: String,
    pub(crate) pass: String,
    pub(crate) label: String,
}

impl AppState {
    pub(crate) fn submit_search(&mut self, raw: &str) {
        let q = raw.trim().to_owned();
        if q.is_empty() {
            return;
        }
        self.navigate(Route::Search);
        self.search_query.clone_from(&q);
        self.search_offset = 0;
        self.search_next = None;
        self.pending.search = Some(self.request(Command::Search {
            query: SearchQuery {
                q,
                limit: Some(SEARCH_LIMIT),
                library_id: None,
                offset: None,
            },
        }));
        self.focus = Focus::Main;
    }

    pub(crate) fn start_new_playlist(&mut self, tracks: Vec<Id>) {
        self.pending_tracks = tracks;
        self.open_modal(Modal::NewPlaylist);
    }

    pub(crate) fn start_add_to_playlist(&mut self, tracks: Vec<Id>) {
        if tracks.is_empty() {
            self.set_banner(Banner::Error(
                self.locale().t("common.no_track_selected").into(),
            ));
            return;
        }
        self.pending_tracks = tracks;
        self.open_modal(Modal::AddToPlaylist);
    }

    pub(crate) fn add_pending_to_playlist(&mut self, playlist_id: Id) {
        let tracks = std::mem::take(&mut self.pending_tracks);
        self.dispatch(Command::AddToPlaylist {
            id: playlist_id,
            tracks,
        });
        self.modal = None;
    }

    pub(crate) fn playlist_name(&self, id: Id) -> String {
        self.library
            .playlists
            .iter()
            .find(|p| p.id == id)
            .map_or_else(String::new, |p| p.name.clone())
    }

    pub(crate) fn submit_playlist_name(&mut self, raw: &str) {
        let name = raw.trim().to_owned();
        if name.is_empty() {
            self.set_banner(Banner::Error(
                self.locale().t("common.playlist_name_required").into(),
            ));
            return;
        }
        if let Some(Modal::RenamePlaylist(id)) = self.modal {
            self.dispatch(Command::RenamePlaylist { id, name });
        } else {
            let tracks = std::mem::take(&mut self.pending_tracks);
            self.dispatch(Command::CreatePlaylist { name, tracks });
        }
        self.modal = None;
    }

    pub(crate) fn confirm_delete_playlist(&mut self) {
        if let Some(Modal::ConfirmDeletePlaylist(id)) = self.modal {
            self.dispatch(Command::DeletePlaylist { id });
        }
        self.modal = None;
    }

    pub(crate) fn submit_invite(&mut self, raw: &str) {
        let username = raw.trim().to_owned();
        if username.is_empty() {
            self.set_banner(Banner::Error(
                self.locale().t("common.jam_username_required").into(),
            ));
            return;
        }
        let role = self.invite_role;
        self.dispatch(Command::InviteToSession { username, role });
        self.invite_role = MemberRole::Contributor;
        self.modal = None;
    }

    pub(crate) fn cycle_invite_role(&mut self) {
        self.invite_role = if self.invite_role == MemberRole::Controller {
            MemberRole::Contributor
        } else {
            MemberRole::Controller
        };
    }

    /// Returns whether the form was accepted, so the caller can clear the password field.
    pub(crate) fn submit_sign_in(&mut self, form: SignInForm) -> bool {
        let command = Command::sign_in_form(
            &form.url,
            &form.user,
            SecretString::new(form.pass),
            &form.label,
        );
        match command {
            Ok(command) => {
                self.set_banner(Banner::Info(self.locale().t("common.signing_in").into()));
                self.pending.sign_in = Some(self.request(command));
                true
            }
            Err(err) => {
                self.set_banner(Banner::Error(err.message(self.locale())));
                false
            }
        }
    }
}

fn read_m3u(path: &Path) -> Result<String, &'static str> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).map_err(|_| "common.import_unreadable")?;
    let limit = claveso_core::protocol::limits::MAX_M3U_BYTES;
    let mut buffer = Vec::new();
    file.take(u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_end(&mut buffer)
        .map_err(|_| "common.import_unreadable")?;
    if buffer.len() > limit {
        return Err("common.import_too_large");
    }
    String::from_utf8(buffer).map_err(|_| "common.import_not_utf8")
}

impl AppState {
    pub(crate) fn submit_import_path(&mut self, raw: &str) {
        let path = raw.trim();
        if path.is_empty() {
            self.set_banner(Banner::Error(
                self.locale().t("common.playlist_path_required").into(),
            ));
            return;
        }
        match read_m3u(Path::new(path)) {
            Ok(content) => {
                self.dispatch(Command::ImportPlaylist {
                    name: None,
                    content,
                });
                self.modal = None;
            }
            Err(key) => {
                self.set_banner(Banner::Error(self.locale().t(key).into()));
            }
        }
    }

    pub(crate) fn submit_export_path(&mut self, id: Id, raw: &str) {
        let path = raw.trim();
        if path.is_empty() {
            self.set_banner(Banner::Error(
                self.locale().t("common.playlist_path_required").into(),
            ));
            return;
        }
        let request_id = self.request(Command::ExportPlaylist { id });
        self.export_target = Some((request_id, id, PathBuf::from(path)));
        self.modal = None;
    }
}
