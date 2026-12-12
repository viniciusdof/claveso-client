use std::collections::HashSet;

use claveso_core::protocol::{Id, PlaylistDetail, Track};
use claveso_core::{
    AuthState, Command, Event, absorb_page, album_query, artist_query, next_page_offset, page_query,
};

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
        if let Some(event) = self.apply_list_event(event) {
            self.apply_ui_event(event);
        }
    }

    /// Returns `None` for the paginated list events it consumes.
    fn apply_list_event(&mut self, event: Event) -> Option<Event> {
        match event {
            Event::AlbumsLoaded { page, .. } => {
                let added = !page.items.is_empty();
                let accepted = absorb_page(
                    &mut self.library.albums,
                    &mut self.library.albums_total,
                    &mut self.library.albums_cursor,
                    page,
                );
                if accepted
                    && added
                    && let Some(offset) =
                        next_page_offset(self.library.albums_total, self.library.albums_cursor)
                {
                    self.dispatch(Command::LoadAlbums {
                        query: album_query(Some(offset)),
                    });
                }
            }
            Event::ArtistsLoaded { page, .. } => {
                let added = !page.items.is_empty();
                let accepted = absorb_page(
                    &mut self.library.artists,
                    &mut self.library.artists_total,
                    &mut self.library.artists_cursor,
                    page,
                );
                if accepted
                    && added
                    && let Some(offset) =
                        next_page_offset(self.library.artists_total, self.library.artists_cursor)
                {
                    self.dispatch(Command::LoadArtists {
                        query: artist_query(Some(offset)),
                    });
                }
            }
            Event::PlaylistsLoaded { page, .. } => {
                let added = !page.items.is_empty();
                let accepted = absorb_page(
                    &mut self.library.playlists,
                    &mut self.library.playlists_total,
                    &mut self.library.playlists_cursor,
                    page,
                );
                let mut seen = HashSet::new();
                self.library.playlists.retain(|p| seen.insert(p.id));
                if accepted
                    && added
                    && let Some(offset) = next_page_offset(
                        self.library.playlists_total,
                        self.library.playlists_cursor,
                    )
                {
                    self.dispatch(Command::LoadPlaylists {
                        query: page_query(Some(offset)),
                    });
                }
            }
            Event::HistoryLoaded { page, .. } => {
                for id in page.items.iter().filter_map(|entry| entry.track_id) {
                    if self.resolve_track(id).is_none() {
                        self.dispatch(Command::LoadTrack { id });
                    }
                }
                absorb_page(
                    &mut self.library.history,
                    &mut self.library.history_total,
                    &mut self.library.history_cursor,
                    page,
                );
                let mut seen = HashSet::new();
                self.library
                    .history
                    .retain(|entry| seen.insert((entry.started_at, entry.track_id)));
            }
            other => return Some(other),
        }
        None
    }

    fn apply_ui_event(&mut self, event: Event) {
        match event {
            Event::AlbumLoaded { request_id, detail } => {
                self.remember_tracks(&detail.tracks);
                if self.pending.detail == Some(request_id)
                    && self.route == Route::AlbumDetail(detail.album.id)
                {
                    self.library.detail = Detail::Album(detail);
                }
            }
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
            Event::PlaylistLoaded { detail, .. } => self.apply_playlist_detail(detail),
            Event::PlaylistUpdated { detail, .. } => {
                self.apply_playlist_detail(detail);
                self.set_banner(Banner::Info("Playlist updated".to_owned()));
            }
            Event::PlaylistDeleted { id, .. } => {
                let before = self.library.playlists.len();
                self.library.playlists.retain(|p| p.id != id);
                let removed = i64::try_from(before - self.library.playlists.len()).unwrap_or(0);
                self.library.playlists_total = self.library.playlists_total.saturating_sub(removed);
                self.forget_route(Route::PlaylistDetail(id));
                self.set_banner(Banner::Info("Playlist deleted".to_owned()));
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
            Event::CoverReady { .. }
            | Event::AlbumsLoaded { .. }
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
        let summary = detail.playlist.clone();
        if let Some(index) = self
            .library
            .playlists
            .iter()
            .position(|p| p.id == summary.id)
        {
            self.library.playlists[index] = summary;
        } else {
            self.library.playlists.push(summary);
            self.library.playlists_total = self
                .library
                .playlists_total
                .max(i64::try_from(self.library.playlists.len()).unwrap_or(i64::MAX));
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
                self.load_library_lists();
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
