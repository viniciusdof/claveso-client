use std::collections::HashSet;
use std::sync::Arc;

use claveso_core::protocol::{Album, Id, PlaylistDetail, Track};
use claveso_core::{
    AuthState, Command, Event, absorb_page, album_query, artist_query, next_page_offset, page_query,
};

use super::{AppState, Banner, COVER_LARGE, COVER_THUMB, Detail, Library, Modal, Route};

const HOME_ALBUM_COVERS: usize = 5;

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
        if let Some(event) = self.apply_list_event(event) {
            self.apply_ui_event(event);
        }
    }

    /// Returns `None` for the paginated list events it consumes.
    fn apply_list_event(&mut self, event: Event) -> Option<Event> {
        match event {
            Event::AlbumsLoaded { page, .. } => {
                let added = !page.items.is_empty();
                let first = page.offset == 0;
                let from = if first { 0 } else { self.library.albums.len() };
                let accepted = absorb_page(
                    &mut self.library.albums,
                    &mut self.library.albums_total,
                    &mut self.library.albums_cursor,
                    page,
                );
                self.request_page_covers(from);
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
            Event::HistoryLoaded { page, .. } => {
                for id in page.items.iter().filter_map(|entry| entry.track_id) {
                    match self.resolve_track(id).cloned() {
                        Some(track) => self.ensure_track_cover(&track, COVER_THUMB),
                        None => {
                            self.dispatch(Command::LoadTrack { id });
                        }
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
                let before = self.library.playlists.len();
                self.library.playlists.retain(|p| p.id != id);
                let removed = i64::try_from(before - self.library.playlists.len()).unwrap_or(0);
                self.library.playlists_total = self.library.playlists_total.saturating_sub(removed);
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

    /// Requests covers for the album rows the current route renders.
    pub(super) fn ensure_list_covers(&mut self) {
        let limit = match self.route {
            Route::Albums => usize::MAX,
            Route::Home => HOME_ALBUM_COVERS,
            _ => return,
        };
        let covers: Vec<(Id, bool)> = self
            .library
            .albums
            .iter()
            .take(limit)
            .map(|album| (album.id, album.has_cover))
            .collect();
        for (id, has_cover) in covers {
            if has_cover {
                self.covers.request(self.core.as_ref(), id, COVER_THUMB);
            }
        }
    }

    /// Requests covers for the album rows added to a page the current route renders.
    fn request_page_covers(&mut self, from: usize) {
        let covers: Vec<(Id, bool)> = match self.route {
            Route::Albums => self.library.albums[from..]
                .iter()
                .map(|album| (album.id, album.has_cover))
                .collect(),
            Route::Home if from == 0 => self
                .library
                .albums
                .iter()
                .take(HOME_ALBUM_COVERS)
                .map(|album| (album.id, album.has_cover))
                .collect(),
            _ => Vec::new(),
        };
        for (id, has_cover) in covers {
            if has_cover {
                self.covers.request(self.core.as_ref(), id, COVER_THUMB);
            }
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
