use std::sync::Arc;

use claveso_core::protocol::{Album, Id, PlaylistDetail, Track};
use claveso_core::{AuthState, Command, Event};

use super::{AppState, Banner, COVER_LARGE, COVER_THUMB, Detail, Library, Modal, Route};

impl AppState {
    pub(crate) fn poll_core(&mut self) -> bool {
        let mut pending: Vec<Event> = Vec::new();
        if let Some(events) = &self.events {
            pending.extend(std::iter::from_fn(|| events.try_recv()));
        }
        let mut changed = !pending.is_empty();
        for event in pending {
            self.apply_event(event);
        }
        if let Some(core) = &self.core {
            let next = core.snapshot();
            if !Arc::ptr_eq(&self.snapshot, &next) {
                self.snapshot = next;
                changed = true;
            }
        }
        let theme = self.snapshot.ui.theme;
        if self.theme.variant != theme {
            self.set_theme(theme);
            changed = true;
        }
        changed |= self.sync_auth_bootstrap();
        if let Some(track) = self.snapshot.now_playing.track.clone() {
            self.ensure_track_cover(&track, COVER_THUMB);
        }
        changed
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
        if !self.apply_library_event(&event) {
            self.apply_ui_event(event);
        }
    }

    /// Returns `false` for events that only affect the UI shell.
    fn apply_library_event(&mut self, event: &Event) -> bool {
        match event {
            Event::AlbumsLoaded { page, .. } => {
                for album in &page.items {
                    self.ensure_album_cover(album, COVER_THUMB);
                }
                self.library.albums.clone_from(&page.items);
            }
            Event::PlaylistsLoaded { page, .. } => self.library.playlists.clone_from(&page.items),
            Event::ArtistsLoaded { page, .. } => self.library.artists.clone_from(&page.items),
            Event::HistoryLoaded { page, .. } => {
                for id in page.items.iter().filter_map(|entry| entry.track_id) {
                    match self.resolve_track(id).cloned() {
                        Some(track) => self.ensure_track_cover(&track, COVER_THUMB),
                        None => {
                            self.dispatch(Command::LoadTrack { id });
                        }
                    }
                }
                self.library.history.clone_from(&page.items);
            }
            _ => return false,
        }
        true
    }

    fn apply_ui_event(&mut self, event: Event) {
        match event {
            Event::AlbumLoaded { request_id, detail } => {
                self.remember_tracks(&detail.tracks);
                self.ensure_album_cover(&detail.album, COVER_LARGE);
                if self.pending.detail == Some(request_id)
                    && self.route == Route::AlbumDetail(detail.album.id)
                {
                    self.library.detail = Detail::Album(detail);
                }
            }
            Event::ArtistLoaded { request_id, detail } => {
                for album in &detail.albums {
                    self.ensure_album_cover(album, COVER_THUMB);
                }
                if self.pending.detail == Some(request_id)
                    && self.route == Route::ArtistDetail(detail.artist.id)
                {
                    self.library.detail = Detail::Artist(detail);
                }
            }
            Event::TrackLoaded { track, .. } => {
                self.ensure_track_cover(&track, COVER_LARGE);
                self.library.track_cache.insert(track.id, *track);
            }
            Event::SearchCompleted {
                request_id,
                results,
                ..
            } => {
                if self.pending.search != Some(request_id) {
                    return;
                }
                self.remember_tracks(&results.tracks);
                for album in &results.albums {
                    self.ensure_album_cover(album, COVER_THUMB);
                }
                for track in &results.tracks {
                    self.ensure_track_cover(track, COVER_THUMB);
                }
                self.library.search_results = Some(*results);
            }
            Event::PlaylistLoaded { detail, .. } => self.apply_playlist_detail(detail),
            Event::PlaylistUpdated { detail, .. } => {
                self.apply_playlist_detail(detail);
                self.banner = Some(Banner::Info("Playlist updated".to_owned()));
            }
            Event::PlaylistDeleted { id, .. } => {
                self.library.playlists.retain(|p| p.id != id);
                self.forget_route(Route::PlaylistDetail(id));
                self.banner = Some(Banner::Info("Playlist deleted".to_owned()));
            }
            Event::LyricsLoaded {
                track_id, lyrics, ..
            } => {
                self.library.track_lyrics.insert(track_id, lyrics);
            }
            Event::CoverReady {
                request_id,
                album_id,
                size,
                path,
            } => self.covers.ready(request_id, album_id, size, &path),
            Event::SignedIn { request_id } => {
                if self
                    .pending
                    .sign_in
                    .take_if(|id| *id == request_id)
                    .is_some()
                    && self.modal == Some(Modal::SignIn)
                {
                    self.modal = None;
                }
            }
            Event::Notice { message } => self.banner = Some(Banner::Info(message)),
            Event::Error { request_id, error } => {
                if request_id.is_some_and(|id| self.covers.take_failed(id)) {
                    return;
                }
                if request_id.is_some() && request_id == self.pending.sign_in {
                    self.pending.sign_in = None;
                }
                self.banner = Some(Banner::Error(error.to_string()));
            }
            Event::AlbumsLoaded { .. }
            | Event::ArtistsLoaded { .. }
            | Event::PlaylistsLoaded { .. }
            | Event::HistoryLoaded { .. } => {}
        }
    }

    fn apply_playlist_detail(&mut self, detail: Box<PlaylistDetail>) {
        let tracks: Vec<Track> = detail
            .entries
            .iter()
            .filter_map(|e| e.track.clone())
            .collect();
        self.remember_tracks(&tracks);
        for track in &tracks {
            self.ensure_track_cover(track, COVER_THUMB);
        }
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

    pub(super) fn sync_auth_bootstrap(&mut self) -> bool {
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
                if matches!(self.banner, Some(Banner::Info(_))) {
                    self.banner = None;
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
        self.pending = super::Pending {
            sign_in: self.pending.sign_in.take(),
            ..super::Pending::default()
        };
        self.covers.clear();
        self.history_stack.clear();
        self.route = Route::Home;
        self.popover = None;
    }

    fn remember_tracks(&mut self, tracks: &[Track]) {
        for track in tracks {
            self.library.track_cache.insert(track.id, track.clone());
        }
    }

    fn ensure_album_cover(&mut self, album: &Album, size: u32) {
        if album.has_cover {
            self.covers.request(self.core.as_ref(), album.id, size);
        }
    }

    fn ensure_track_cover(&mut self, track: &Track, size: u32) {
        let Some(album_ref) = &track.album else {
            return;
        };
        let known_without_cover = self
            .library
            .albums
            .iter()
            .any(|a| a.id == album_ref.id && !a.has_cover);
        if !known_without_cover {
            self.covers.request(self.core.as_ref(), album_ref.id, size);
        }
    }
}
