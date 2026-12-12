use claveso_core::protocol::{Id, PlaylistDetail, Track};
use claveso_core::{AuthState, Command, Event};

use super::{AppState, Banner, Detail, Library, Modal, Pending, Route};

impl AppState {
    /// Drains core events and the latest snapshot; returns whether anything changed.
    pub(crate) fn poll_core(&mut self) -> bool {
        let pending: Vec<Event> = std::iter::from_fn(|| self.events.try_recv()).collect();
        let mut changed = !pending.is_empty();
        for event in pending {
            self.apply_event(event);
        }
        let next = self.core.snapshot();
        if !std::sync::Arc::ptr_eq(&self.snapshot, &next) {
            if self.theme != next.ui.theme {
                self.theme = next.ui.theme;
            }
            self.snapshot = next;
            changed = true;
        }
        changed | self.sync_auth_bootstrap()
    }

    pub(crate) fn resolve_track(&self, id: Id) -> Option<&Track> {
        self.snapshot
            .now_playing
            .track
            .as_ref()
            .filter(|t| t.id == id)
            .or_else(|| self.snapshot.queue_tracks.get(&id))
            .or_else(|| self.library.track_cache.get(&id))
    }

    fn apply_event(&mut self, event: Event) {
        match event {
            Event::AlbumsLoaded { page, .. } => self.library.albums = page.items,
            Event::AlbumLoaded { request_id, detail } => {
                self.remember_tracks(&detail.tracks);
                if self.pending.detail == Some(request_id)
                    && self.route == Route::AlbumDetail(detail.album.id)
                {
                    self.library.detail = Detail::Album(detail);
                }
            }
            Event::ArtistsLoaded { page, .. } => self.library.artists = page.items,
            Event::ArtistLoaded { request_id, detail } => {
                if self.pending.detail == Some(request_id)
                    && self.route == Route::ArtistDetail(detail.artist.id)
                {
                    self.library.detail = Detail::Artist(detail);
                }
            }
            Event::TrackLoaded { track, .. } => {
                self.library.track_cache.insert(track.id, *track);
            }
            Event::SearchCompleted {
                request_id,
                query,
                results,
            } => {
                if self.pending.search != Some(request_id) {
                    return;
                }
                self.remember_tracks(&results.tracks);
                self.search_query = query;
                self.library.search_results = Some(*results);
            }
            Event::PlaylistsLoaded { page, .. } => self.library.playlists = page.items,
            Event::PlaylistLoaded { detail, .. } => self.apply_playlist_detail(detail),
            Event::PlaylistUpdated { detail, .. } => {
                self.apply_playlist_detail(detail);
                self.set_banner(Banner::Info("Playlist updated".to_owned()));
            }
            Event::PlaylistDeleted { id, .. } => {
                self.library.playlists.retain(|p| p.id != id);
                self.forget_route(Route::PlaylistDetail(id));
                self.set_banner(Banner::Info("Playlist deleted".to_owned()));
            }
            Event::HistoryLoaded { page, .. } => {
                for id in page.items.iter().filter_map(|entry| entry.track_id) {
                    if self.resolve_track(id).is_none() {
                        self.dispatch(Command::LoadTrack { id });
                    }
                }
                self.library.history = page.items;
            }
            Event::LyricsLoaded {
                track_id, lyrics, ..
            } => {
                self.library.track_lyrics.insert(track_id, lyrics);
            }
            Event::SignedIn { request_id } => {
                if self
                    .pending
                    .sign_in
                    .take_if(|id| *id == request_id)
                    .is_some()
                    && self.modal == Some(Modal::SignIn)
                {
                    self.modal = None;
                    self.set_banner(Banner::Info("Signed in".to_owned()));
                }
            }
            Event::Notice { message } => self.set_banner(Banner::Info(message)),
            Event::Error { request_id, error } => {
                if request_id.is_some() && request_id == self.pending.sign_in {
                    self.pending.sign_in = None;
                }
                self.set_banner(Banner::Error(error.to_string()));
            }
            Event::CoverReady { .. } => {}
        }
    }

    fn apply_playlist_detail(&mut self, detail: Box<PlaylistDetail>) {
        let tracks: Vec<Track> = detail
            .entries
            .iter()
            .filter_map(|e| e.track.clone())
            .collect();
        self.remember_tracks(&tracks);
        let summary = detail.playlist.clone();
        match self
            .library
            .playlists
            .iter_mut()
            .find(|p| p.id == summary.id)
        {
            Some(slot) => *slot = summary,
            None => self.library.playlists.push(summary),
        }
        if self.route == Route::PlaylistDetail(detail.playlist.id) {
            self.library.detail = Detail::Playlist(detail);
        }
    }

    fn sync_auth_bootstrap(&mut self) -> bool {
        match &self.snapshot.auth {
            AuthState::SignedIn { profile_id, .. } => {
                if self.bootstrapped_profile.as_ref() == Some(profile_id) {
                    return false;
                }
                let first_profile = self.bootstrapped_profile.is_none();
                self.bootstrapped_profile = Some(profile_id.clone());
                if !first_profile {
                    self.reset_library();
                }
                self.load_library_lists(true);
                true
            }
            AuthState::SignedOut => {
                let mut changed = false;
                if self.bootstrapped_profile.take().is_some() {
                    self.reset_library();
                    changed = true;
                }
                if self.modal.is_none() && self.snapshot.profiles.is_empty() {
                    self.open_modal(Modal::SignIn);
                    changed = true;
                }
                changed
            }
            AuthState::SigningIn { .. } => false,
        }
    }

    fn reset_library(&mut self) {
        self.library = Library::default();
        self.pending = Pending {
            sign_in: self.pending.sign_in.take(),
            ..Pending::default()
        };
        self.history_stack.clear();
        self.route = Route::Home;
        self.selected = 0;
        self.search_query.clear();
        self.popover = None;
    }

    fn remember_tracks(&mut self, tracks: &[Track]) {
        for track in tracks {
            self.library.track_cache.insert(track.id, track.clone());
        }
    }
}
