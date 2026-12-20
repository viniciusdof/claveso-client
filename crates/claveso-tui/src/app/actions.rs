use claveso_core::protocol::Id;
use claveso_core::{Command, PlaylistExt};
use opentui::prelude::*;

use super::TuiApp;
use crate::input::KeyAction;
use crate::screens::{self, Action};
use crate::shell::sidebar;
use crate::state::{ArtistTab, Detail, Focus, HomeFilter, Modal, Overlay, Popover, Route, SongTab};

impl TuiApp {
    pub(super) fn activate(&self, action: Action) {
        self.with_state(|state| {
            let closes = matches!(
                state.overlay(),
                Some(Overlay::Popover(Popover::Devices | Popover::Profile))
            );
            match action {
                Action::None => return,
                Action::Go(route) => {
                    state.close_overlay();
                    state.navigate(route);
                    return;
                }
                Action::Commands(commands) => {
                    for cmd in commands {
                        state.dispatch(cmd);
                    }
                }
                Action::Modal(modal) => {
                    state.open_modal(modal);
                    return;
                }
                Action::NewPlaylist => {
                    let tracks = std::mem::take(&mut state.pending_tracks);
                    state.start_new_playlist(tracks);
                    return;
                }
                Action::AddToPlaylist(tracks) => {
                    state.start_add_to_playlist(tracks);
                    return;
                }
                Action::AddPendingTo(id) => state.add_pending_to_playlist(id),
                Action::RenamePlaylist(id) => {
                    state.open_modal(Modal::RenamePlaylist(id));
                    return;
                }
                Action::LoadMoreSearch => state.load_more_search(),
                Action::ConfirmDelete => state.confirm_delete_playlist(),
                Action::SelectGenre(genre) => state.apply_genre(genre),
                Action::CloseOverlay => {
                    state.close_overlay();
                }
                Action::Smart(action) => state.apply_smart_action(action),
            }
            if closes {
                state.popover = None;
            }
        });
    }

    pub(super) fn activate_sidebar(&self, index: usize) {
        let row = {
            let state = self.state.borrow();
            sidebar::rows(&state).get(index).cloned()
        };
        let Some(row) = row else {
            return;
        };
        let toggles = {
            let state = self.state.borrow();
            row.action == Action::Go(Route::Playlists) && state.route == Route::Playlists
        };
        if toggles {
            self.with_state(|s| s.playlists_expanded = !s.playlists_expanded);
        } else {
            self.activate(row.action);
        }
    }

    pub(super) fn select_tab(&self, index: usize) {
        self.with_state(|state| match state.route {
            Route::Home => {
                state.home_filter = HomeFilter::ALL[index.min(HomeFilter::ALL.len() - 1)];
                state.selected = 0;
            }
            Route::ArtistDetail(_) => {
                state.artist_tab = ArtistTab::ALL[index.min(ArtistTab::ALL.len() - 1)];
                state.selected = 0;
            }
            Route::SongDetail(_) => {
                state.song_tab = SongTab::ALL[index.min(SongTab::ALL.len() - 1)];
            }
            _ => {}
        });
    }

    fn cycle_tab(&self, backwards: bool) {
        let tabs = {
            let state = self.state.borrow();
            screens::view(&state).tabs
        };
        let Some(tabs) = tabs else {
            return;
        };
        let len = tabs.labels.len();
        let next = if backwards {
            (tabs.selected + len - 1) % len
        } else {
            (tabs.selected + 1) % len
        };
        self.select_tab(next);
    }

    pub(super) fn run_terminal(&self, cx: &mut Cx<'_>, action: KeyAction) {
        match action {
            KeyAction::Quit => cx.quit(),
            KeyAction::Search => self.with_state(|s| s.focus = Focus::Search),
            KeyAction::FocusNext => self.with_state(|s| {
                s.focus = if s.focus == Focus::Sidebar {
                    Focus::Main
                } else {
                    Focus::Sidebar
                };
            }),
            KeyAction::FocusSidebar => self.with_state(|s| s.focus = Focus::Sidebar),
            KeyAction::FocusMain => self.with_state(|s| s.focus = Focus::Main),
            KeyAction::Back => self.with_state(|s| {
                s.navigate_back();
            }),
            KeyAction::PrevTab => self.cycle_tab(true),
            KeyAction::NextTab => self.cycle_tab(false),
            KeyAction::AddToPlaylist => {
                let track = self.selected_main_row().and_then(|r| r.track);
                self.with_state(|s| s.start_add_to_playlist(track.into_iter().collect()));
            }
            KeyAction::Enqueue => {
                if let Some(id) = self.selected_main_row().and_then(|r| r.track) {
                    self.with_state(|s| s.dispatch(Command::Enqueue { tracks: vec![id] }));
                }
            }
            KeyAction::TrackInfo => {
                if let Some(id) = self.selected_main_row().and_then(|r| r.track) {
                    self.with_state(|s| s.navigate(Route::SongDetail(id)));
                }
            }
            KeyAction::Rename => {
                if let Some(id) = self.selected_playlist() {
                    self.activate(Action::RenamePlaylist(id));
                }
            }
            KeyAction::Delete => self.delete_selected(),
            KeyAction::MoveUp | KeyAction::MoveDown => self.move_selected(action),
            KeyAction::Filter => self.with_state(|s| {
                if matches!(s.route, Route::AlbumDetail(_)) {
                    s.focus = Focus::Filter;
                }
            }),
            KeyAction::LibraryFilters => self.with_state(|s| {
                if matches!(s.route, Route::Albums | Route::Artists) {
                    s.open_library_filters();
                }
            }),
            KeyAction::Favorite => {
                if let Some(target) = self.selected_main_row().and_then(|r| r.favorite) {
                    self.with_state(|s| {
                        s.dispatch(Command::SetFavorite {
                            kind: target.kind,
                            id: target.id,
                            favorite: !target.favorite,
                        });
                    });
                }
            }
            KeyAction::FavoritesOnly => self.with_state(|s| {
                if matches!(s.route, Route::Albums | Route::Artists) {
                    s.toggle_favorites_only();
                }
            }),
            KeyAction::Sort => self.with_state(|s| {
                if s.route == Route::Albums {
                    s.cycle_album_sort();
                }
            }),
            KeyAction::Genres => self.with_state(|s| {
                if matches!(s.route, Route::Albums | Route::Artists | Route::Tracks) {
                    s.open_genres();
                }
            }),
            _ => {}
        }
    }

    fn selected_playlist(&self) -> Option<Id> {
        let row = self.selected_main_row();
        let id = row
            .as_ref()
            .and_then(|r| r.playlist.or(r.entry.map(|e| e.playlist_id)))
            .or_else(|| match self.state.borrow().route {
                Route::PlaylistDetail(id) => Some(id),
                _ => None,
            })?;
        let state = self.state.borrow();
        let read_only = state
            .library
            .playlists
            .iter()
            .any(|p| p.id == id && p.is_read_only())
            || matches!(&state.library.detail, Detail::Playlist(detail)
                if detail.playlist.id == id && detail.playlist.is_read_only());
        (!read_only).then_some(id)
    }

    fn delete_selected(&self) {
        let Some(row) = self.selected_main_row() else {
            return;
        };
        if let Some(slot) = row.entry {
            self.with_state(|s| {
                s.dispatch(Command::RemoveFromPlaylist {
                    id: slot.playlist_id,
                    position: slot.position,
                });
            });
        } else if let Some(id) = row.playlist
            && self.selected_playlist() == Some(id)
        {
            self.activate(Action::Modal(Modal::ConfirmDeletePlaylist(id)));
        }
    }

    fn move_selected(&self, action: KeyAction) {
        let Some(slot) = self.selected_main_row().and_then(|r| r.entry) else {
            return;
        };
        let to = if action == KeyAction::MoveUp {
            slot.position.checked_sub(1)
        } else {
            Some(slot.position + 1).filter(|to| *to < slot.len)
        };
        let Some(to) = to else {
            return;
        };
        self.with_state(|s| {
            s.dispatch(Command::MoveInPlaylist {
                id: slot.playlist_id,
                from: slot.position,
                to,
            });
            s.selected = (s.selected + to).saturating_sub(slot.position);
        });
    }
}
