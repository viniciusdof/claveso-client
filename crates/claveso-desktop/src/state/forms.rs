use claveso_core::protocol::{Id, MemberRole, SearchQuery};
use claveso_core::{Command, LibraryFilter, SecretString};
use std::path::{Path, PathBuf};

use rune::TextEdit;

use super::{AppState, Banner, Modal, Route, SEARCH_LIMIT};

pub(crate) struct SignInForm {
    pub(crate) url: TextEdit,
    pub(crate) user: TextEdit,
    pub(crate) pass: TextEdit,
    pub(crate) label: TextEdit,
}

impl Default for SignInForm {
    fn default() -> Self {
        Self {
            url: TextEdit::new("http://127.0.0.1:3000"),
            user: TextEdit::default(),
            pass: TextEdit::default(),
            label: TextEdit::default(),
        }
    }
}

impl AppState {
    pub(crate) fn submit_search(&mut self) {
        let q = self.search_input.text.trim().to_owned();
        if q.is_empty() {
            return;
        }
        self.navigate(Route::Search);
        self.library.search_offset = 0;
        self.library.search_next = None;
        self.pending.search = self.request(Command::Search {
            query: SearchQuery {
                q,
                limit: Some(SEARCH_LIMIT),
                library_id: None,
                offset: None,
            },
        });
    }

    pub(crate) fn start_new_playlist(&mut self, tracks: Vec<Id>) {
        self.pending_tracks = tracks;
        self.playlist_name = TextEdit::default();
        self.open_modal(Modal::NewPlaylist);
    }

    pub(crate) fn start_rename_playlist(&mut self, id: Id) {
        let name = self
            .library
            .playlists
            .iter()
            .find(|p| p.id == id)
            .map_or_else(String::new, |p| p.name.clone());
        self.playlist_name = TextEdit::new(&name);
        self.open_modal(Modal::RenamePlaylist(id));
    }

    pub(crate) fn start_add_to_playlist(&mut self, tracks: Vec<Id>) {
        if tracks.is_empty() {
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

    pub(crate) fn submit_playlist_name(&mut self) {
        let name = self.playlist_name.text.trim().to_owned();
        if name.is_empty() {
            self.banner = Some(Banner::Error(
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
        self.playlist_name = TextEdit::default();
        self.modal = None;
    }

    pub(crate) fn start_invite(&mut self) {
        self.invite_username = TextEdit::default();
        self.invite_role = MemberRole::Contributor;
        self.open_modal(Modal::Invite);
    }

    pub(crate) fn cycle_invite_role(&mut self) {
        self.invite_role = match self.invite_role {
            MemberRole::Controller => MemberRole::Contributor,
            MemberRole::Owner | MemberRole::Contributor => MemberRole::Controller,
        };
    }

    pub(crate) fn submit_invite(&mut self) {
        let username = self.invite_username.text.trim().to_owned();
        if username.is_empty() {
            self.banner = Some(Banner::Error(
                self.locale().t("common.jam_username_required").into(),
            ));
            return;
        }
        let role = self.invite_role;
        self.dispatch(Command::InviteToSession { username, role });
        self.invite_username = TextEdit::default();
        self.modal = None;
    }

    pub(crate) fn start_filters(&mut self) {
        self.filter_input = TextEdit::new(self.library.filter.to_query_string());
        self.open_modal(Modal::Filters);
    }

    pub(crate) fn open_genres(&mut self) {
        self.dispatch(Command::LoadGenres);
        self.open_modal(Modal::Genres);
    }

    pub(crate) fn select_genre(&mut self, genre: Option<String>) {
        self.library.filter.genre = genre;
        self.modal = None;
        self.reload_lists();
    }

    pub(crate) fn submit_filters(&mut self) {
        let parsed = LibraryFilter::parse(self.filter_input.text.trim());
        self.library.filter.genre = parsed.genre;
        self.library.filter.year = parsed.year;
        self.library.filter.compilation = parsed.compilation;
        self.filter_input = TextEdit::default();
        self.modal = None;
        self.reload_lists();
    }

    pub(crate) fn confirm_delete_playlist(&mut self) {
        if let Some(Modal::ConfirmDeletePlaylist(id)) = self.modal {
            self.dispatch(Command::DeletePlaylist { id });
        }
        self.modal = None;
    }

    pub(crate) fn submit_sign_in(&mut self) {
        let form = &self.sign_in;
        let command = Command::sign_in_form(
            &form.url.text,
            &form.user.text,
            SecretString::new(form.pass.text.clone()),
            &form.label.text,
        );
        match command {
            Ok(command) => {
                self.sign_in.pass = TextEdit::default();
                self.banner = Some(Banner::Info(self.locale().t("common.signing_in").into()));
                self.pending.sign_in = self.request(command);
            }
            Err(err) => self.banner = Some(Banner::Error(err.message(self.locale()))),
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
    pub(crate) fn start_import_playlist(&mut self) {
        self.playlist_path = TextEdit::default();
        self.open_modal(Modal::ImportPlaylist);
    }

    pub(crate) fn start_export_playlist(&mut self, id: Id) {
        self.playlist_path = TextEdit::default();
        self.open_modal(Modal::ExportPlaylist(id));
    }

    pub(crate) fn submit_playlist_path(&mut self) {
        let path = self.playlist_path.text.trim().to_owned();
        if path.is_empty() {
            self.banner = Some(Banner::Error(
                self.locale().t("common.playlist_path_required").into(),
            ));
            return;
        }
        match self.modal {
            Some(Modal::ImportPlaylist) => match read_m3u(Path::new(&path)) {
                Ok(content) => {
                    self.dispatch(Command::ImportPlaylist {
                        name: None,
                        content,
                    });
                    self.modal = None;
                }
                Err(key) => {
                    self.banner = Some(Banner::Error(self.locale().t(key).into()));
                    self.modal = Some(Modal::ImportPlaylist);
                }
            },
            Some(Modal::ExportPlaylist(id)) => {
                if let Some(request_id) = self.request(Command::ExportPlaylist { id }) {
                    self.export_target = Some((request_id, id, PathBuf::from(path)));
                }
                self.modal = None;
            }
            _ => {}
        }
        self.playlist_path = TextEdit::default();
    }
}
