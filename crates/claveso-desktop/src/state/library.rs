use std::collections::HashSet;
use std::sync::Arc;

use claveso_core::protocol::SearchQuery;
use claveso_core::protocol::{Album, AlbumSort, Favorite, Id, Page, PlaylistDetail, Track};
use claveso_core::{
    AuthState, Command, CoreError, Event, RequestId, absorb_page, absorb_search, album_query,
    artist_query, next_page_offset, next_search_offset, page_query, tracks_query,
};

use super::{
    AppState, Banner, COVER_LARGE, COVER_THUMB, Detail, ImageOwner, Library, Modal, RelatedSection,
    Route, SEARCH_LIMIT,
};

const HOME_ALBUM_COVERS: usize = 5;
const HOME_ARTIST_IMAGES: usize = 6;
const SEARCH_ARTIST_IMAGES: usize = 6;
const LIST_ARTIST_IMAGES: usize = 64;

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

    pub(crate) fn apply_event(&mut self, event: Event) {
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
                        query: album_query(&self.library.filter, Some(offset)),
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
                let first = page.offset == 0;
                let from = if first { 0 } else { self.library.artists.len() };
                let accepted = absorb_page(
                    &mut self.library.artists,
                    &mut self.library.artists_total,
                    &mut self.library.artists_cursor,
                    page,
                );
                self.request_page_artist_images(from);
                if accepted
                    && added
                    && let Some(offset) =
                        next_page_offset(self.library.artists_total, self.library.artists_cursor)
                {
                    self.dispatch(Command::LoadArtists {
                        query: artist_query(&self.library.filter, Some(offset)),
                    });
                }
            }
            Event::TracksLoaded { page, .. } => self.absorb_tracks(page),
            Event::FavoritesLoaded { page, .. } => self.absorb_favorites(page),
            Event::HistoryLoaded { page, .. } => {
                for track in page.items.iter().filter_map(|entry| entry.track.as_ref()) {
                    self.ensure_track_cover(track, COVER_THUMB);
                    self.library.track_cache.insert(track.id, track.clone());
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

    fn remove_playlist(&mut self, id: Id) {
        let before = self.library.playlists.len();
        self.library.playlists.retain(|p| p.id != id);
        let removed = i64::try_from(before - self.library.playlists.len()).unwrap_or(0);
        self.library.playlists_total = self.library.playlists_total.saturating_sub(removed);
        self.forget_route(Route::PlaylistDetail(id));
        self.banner = Some(Banner::Info(
            self.locale().t("common.playlist_deleted").into(),
        ));
    }

    fn apply_related_event(&mut self, event: Event) -> Option<Event> {
        match event {
            Event::SimilarArtistsLoaded {
                request_id,
                artist_id,
                related,
            } => {
                if self.pending.similar_artists == Some(request_id)
                    && self.route == Route::ArtistDetail(artist_id)
                {
                    for artist in &related.items {
                        self.ensure_artist_image(artist.id, artist.has_image);
                    }
                    let pending = related.pending;
                    self.library.similar_artists = RelatedSection {
                        items: related.items,
                        sources: related.sources,
                        pending,
                        loaded: true,
                    };
                    if !pending {
                        self.pending.similar_artists = None;
                    }
                }
                None
            }
            Event::ArtistTopTracksLoaded {
                request_id,
                artist_id,
                related,
            } => {
                if self.pending.top_tracks == Some(request_id)
                    && self.route == Route::ArtistDetail(artist_id)
                {
                    let pending = related.pending;
                    for track in &related.items {
                        self.ensure_track_cover(track, COVER_THUMB);
                    }
                    self.remember_tracks(&related.items);
                    self.library.top_tracks = RelatedSection {
                        items: related.items,
                        sources: related.sources,
                        pending,
                        loaded: true,
                    };
                    if !pending {
                        self.pending.top_tracks = None;
                    }
                }
                None
            }
            Event::SimilarTracksLoaded {
                request_id,
                track_id,
                related,
            } => {
                if self.pending.similar_tracks == Some(request_id)
                    && self.route == Route::SongDetail(track_id)
                {
                    let pending = related.pending;
                    for track in &related.items {
                        self.ensure_track_cover(track, COVER_THUMB);
                    }
                    self.remember_tracks(&related.items);
                    self.library.similar_tracks = RelatedSection {
                        items: related.items,
                        sources: related.sources,
                        pending,
                        loaded: true,
                    };
                    if !pending {
                        self.pending.similar_tracks = None;
                    }
                }
                None
            }
            other => Some(other),
        }
    }

    fn apply_image_event(&mut self, event: &Event) -> bool {
        match event {
            Event::CoverReady {
                request_id, path, ..
            }
            | Event::ArtistImageReady {
                request_id, path, ..
            } => {
                self.covers.ready(*request_id, path);
                true
            }
            _ => false,
        }
    }

    fn apply_ui_event(&mut self, event: Event) {
        if self.apply_image_event(&event) {
            return;
        }
        let Some(event) = self.apply_related_event(event) else {
            return;
        };
        match event {
            Event::AlbumLoaded { request_id, detail } => {
                self.remember_tracks(&detail.tracks);
                self.ensure_album_cover(&detail.album, COVER_LARGE);
                if self.pending.detail == Some(request_id)
                    && self.route == Route::AlbumDetail(detail.album.id)
                {
                    self.ensure_album_artist_images(&detail);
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
                    if detail.artist.has_image {
                        self.covers.request(
                            self.core.as_ref(),
                            ImageOwner::Artist,
                            detail.artist.id,
                            COVER_THUMB,
                        );
                    }
                    self.library.detail = Detail::Artist(detail);
                }
            }
            Event::TrackLoaded { track, .. } => {
                self.ensure_track_cover(&track, COVER_LARGE);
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
                self.apply_search_page(query, *results);
            }
            Event::PlaylistLoaded { detail, .. } => self.apply_playlist_detail(detail),
            Event::PlaylistUpdated { request_id, detail } => {
                self.apply_playlist_detail(detail);
                self.finish_smart_update(request_id);
                self.banner = Some(Banner::Info(
                    self.locale().t("common.playlist_updated").into(),
                ));
            }
            Event::PlaylistDeleted { id, .. } => self.remove_playlist(id),
            Event::LyricsLoaded {
                track_id, lyrics, ..
            } => {
                self.library.track_lyrics.insert(track_id, lyrics);
            }
            Event::FavoriteChanged {
                kind, id, favorite, ..
            } => {
                self.apply_favorite(kind, id, favorite);
                if self.route == Route::Favorites {
                    self.dispatch(Command::LoadFavorites {
                        query: page_query(None),
                    });
                }
            }
            Event::GenresLoaded { genres, .. } => {
                self.library.genres = genres;
            }
            Event::JamUpdated { .. } => self.handle_jam_updated(),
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
            Event::AutoplayCompleted { tracks, .. } => self.show_autoplay_outcome(&tracks),
            Event::PlaylistExported {
                request_id,
                id,
                content,
            } => self.finish_playlist_export(request_id, id, &content),
            Event::Error { request_id, error } => self.handle_error(request_id, &error),
            _ => {}
        }
    }

    fn finish_playlist_export(&mut self, request_id: RequestId, id: Id, content: &str) {
        let Some((_, _, path)) = self
            .export_target
            .take_if(|(target_request, target_id, _)| {
                *target_request == request_id && *target_id == id
            })
        else {
            return;
        };
        let l = self.locale();
        let display = path.display().to_string();
        self.banner = Some(match std::fs::write(&path, content) {
            Ok(()) => Banner::Info(l.t("common.playlist_exported").arg("path", display).into()),
            Err(_) => Banner::Error(
                l.t("common.playlist_export_failed")
                    .arg("path", display)
                    .into(),
            ),
        });
    }

    fn show_autoplay_outcome(&mut self, tracks: &[Track]) {
        let l = self.locale();
        let message: String = if tracks.is_empty() {
            l.t("common.autoplay_empty").into()
        } else {
            l.t("common.autoplay_queued")
                .arg(
                    "tracks",
                    l.count(
                        "format.tracks",
                        i64::try_from(tracks.len()).unwrap_or(i64::MAX),
                    ),
                )
                .into()
        };
        self.banner = Some(Banner::Info(message));
    }

    fn handle_error(&mut self, request_id: Option<RequestId>, error: &CoreError) {
        self.tracks_loading = false;
        if let Some(request) = request_id {
            if self
                .export_target
                .as_ref()
                .is_some_and(|(target, _, _)| *target == request)
            {
                self.export_target = None;
            }
            if let Some(index) = self
                .pending
                .discarded_related
                .iter()
                .position(|id| *id == request)
            {
                self.pending.discarded_related.remove(index);
                return;
            }
            if self.pending.similar_artists == Some(request) {
                self.pending.similar_artists = None;
                self.library.similar_artists.pending = false;
                self.library.similar_artists.loaded = true;
            }
            if self.pending.top_tracks == Some(request) {
                self.pending.top_tracks = None;
                self.library.top_tracks.pending = false;
                self.library.top_tracks.loaded = true;
            }
            if self.pending.similar_tracks == Some(request) {
                self.pending.similar_tracks = None;
                self.library.similar_tracks.pending = false;
                self.library.similar_tracks.loaded = true;
            }
        }
        if request_id.is_some_and(|id| self.covers.take_failed(id)) {
            return;
        }
        if self.fail_smart_request(request_id, error) {
            return;
        }
        if request_id.is_some() && request_id == self.pending.sign_in {
            self.pending.sign_in = None;
        }
        if let Some(request) = request_id
            && self.pending.detail == Some(request)
            && matches!(error, CoreError::NotFound(_))
            && let Some((fallback, key)) = missing_detail_target(self.route)
        {
            self.pending.detail = None;
            self.leave_missing_detail(self.route, fallback);
            self.banner = Some(Banner::Error(self.locale().t(key).into()));
            return;
        }
        self.banner = Some(Banner::Error(error.message(self.locale())));
    }

    fn handle_jam_updated(&mut self) {
        self.banner = Some(Banner::Info(self.locale().t("common.jam_updated").into()));
    }

    fn finish_smart_update(&mut self, request_id: RequestId) {
        if self.pending.smart.take_if(|id| *id == request_id).is_some() {
            self.smart = super::SmartEditor::default();
            self.smart_error = None;
            if self.modal == Some(Modal::SmartRules) {
                self.modal = None;
            }
        }
    }

    fn fail_smart_request(&mut self, request_id: Option<RequestId>, error: &CoreError) -> bool {
        if request_id.is_none() || request_id != self.pending.smart {
            return false;
        }
        let message = error.message(self.locale());
        self.pending.smart = None;
        self.smart_error = Some(message);
        true
    }

    fn absorb_tracks(&mut self, page: Page<Track>) {
        self.tracks_loading = false;
        self.remember_tracks(&page.items);
        absorb_page(
            &mut self.library.tracks,
            &mut self.library.tracks_total,
            &mut self.library.tracks_cursor,
            page,
        );
    }

    pub(crate) fn maybe_load_more_tracks(&mut self, near_end: bool) {
        if !near_end
            || self.tracks_loading
            || self.library.tracks_total <= self.library.tracks_cursor
        {
            return;
        }
        self.tracks_loading = true;
        self.dispatch(Command::LoadTracks {
            query: tracks_query(&self.library.filter, Some(self.library.tracks_cursor)),
        });
    }

    fn absorb_favorites(&mut self, page: Page<Favorite>) {
        for favorite in &page.items {
            match favorite {
                Favorite::Track { track } => {
                    self.ensure_track_cover(track, COVER_THUMB);
                    self.library.track_cache.insert(track.id, track.clone());
                }
                Favorite::Album { album } => self.ensure_album_cover(album, COVER_THUMB),
                Favorite::Artist { artist } => {
                    self.ensure_artist_image(artist.id, artist.has_image);
                }
            }
        }
        absorb_page(
            &mut self.library.favorites,
            &mut self.library.favorites_total,
            &mut self.library.favorites_cursor,
            page,
        );
        let mut seen = HashSet::new();
        self.library
            .favorites
            .retain(|favorite| seen.insert(favorite_key(favorite)));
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
        let mut summary = detail.playlist.clone();
        if summary.rules.is_some() {
            summary.track_count = None;
            summary.duration_ms = None;
        }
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
        self.export_target = None;
        self.covers.clear();
        self.history_stack.clear();
        self.route = Route::Home;
        self.popover = None;
    }

    pub(crate) fn toggle_favorites(&mut self) {
        self.library.filter.favorites_only = !self.library.filter.favorites_only;
        self.reload_lists();
    }

    pub(crate) fn cycle_album_sort(&mut self) {
        self.library.filter.sort = match self.library.filter.sort {
            AlbumSort::Title => AlbumSort::Artist,
            AlbumSort::Artist => AlbumSort::ReleaseDate,
            AlbumSort::ReleaseDate => AlbumSort::Added,
            AlbumSort::Added | AlbumSort::Random => AlbumSort::Title,
        };
        self.reload_lists();
    }

    pub(crate) fn reload_lists(&mut self) {
        self.library.albums.clear();
        self.library.albums_total = 0;
        self.library.albums_cursor = 0;
        self.library.artists.clear();
        self.library.artists_total = 0;
        self.library.artists_cursor = 0;
        self.library.tracks.clear();
        self.library.tracks_total = 0;
        self.library.tracks_cursor = 0;
        self.load_library_lists();
    }

    fn apply_search_page(&mut self, query: String, page: claveso_core::protocol::SearchResults) {
        self.remember_tracks(&page.tracks);
        for album in &page.albums {
            self.ensure_album_cover(album, COVER_THUMB);
        }
        for track in &page.tracks {
            self.ensure_track_cover(track, COVER_THUMB);
        }
        if self.library.search_offset == 0 {
            for artist in page.artists.iter().take(SEARCH_ARTIST_IMAGES) {
                self.ensure_artist_image(artist.id, artist.has_image);
            }
        }
        self.library.search_query = query;
        let next = next_search_offset(self.library.search_offset, SEARCH_LIMIT, &page);
        if self.library.search_offset == 0 {
            self.library.search_results = Some(page);
        } else if let Some(existing) = &mut self.library.search_results {
            absorb_search(existing, page);
        } else {
            self.library.search_results = Some(page);
        }
        self.library.search_next = next;
    }

    pub(crate) fn load_more_search(&mut self) {
        let Some(offset) = self.library.search_next else {
            return;
        };
        if self.library.search_query.is_empty() {
            return;
        }
        self.library.search_offset = offset;
        self.library.search_next = None;
        self.pending.search = self.request(Command::Search {
            query: SearchQuery {
                q: self.library.search_query.clone(),
                limit: Some(SEARCH_LIMIT),
                library_id: None,
                offset: Some(offset),
            },
        });
    }

    fn remember_tracks(&mut self, tracks: &[Track]) {
        for track in tracks {
            self.library.track_cache.insert(track.id, track.clone());
        }
    }

    fn ensure_album_cover(&mut self, album: &Album, size: u32) {
        if album.has_cover {
            self.covers
                .request(self.core.as_ref(), ImageOwner::Album, album.id, size);
        }
    }

    /// Requests covers for the album rows the current route renders.
    pub(super) fn ensure_list_covers(&mut self) {
        let limit = match self.route {
            Route::Albums => usize::MAX,
            Route::Home => HOME_ALBUM_COVERS,
            _ => 0,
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
                self.covers
                    .request(self.core.as_ref(), ImageOwner::Album, id, COVER_THUMB);
            }
        }
        let artist_limit = match self.route {
            Route::Artists => LIST_ARTIST_IMAGES,
            Route::Home => HOME_ARTIST_IMAGES,
            _ => 0,
        };
        let artists: Vec<(Id, bool)> = self
            .library
            .artists
            .iter()
            .take(artist_limit)
            .map(|artist| (artist.id, artist.has_image))
            .collect();
        for (id, has_image) in artists {
            self.ensure_artist_image(id, has_image);
        }
    }

    fn request_page_artist_images(&mut self, from: usize) {
        let artists: Vec<(Id, bool)> = match self.route {
            Route::Artists => {
                let end = self.library.artists.len().min(LIST_ARTIST_IMAGES);
                let start = from.min(end);
                self.library.artists[start..end]
                    .iter()
                    .map(|artist| (artist.id, artist.has_image))
                    .collect()
            }
            Route::Home if from == 0 => self
                .library
                .artists
                .iter()
                .take(HOME_ARTIST_IMAGES)
                .map(|artist| (artist.id, artist.has_image))
                .collect(),
            _ => Vec::new(),
        };
        for (id, has_image) in artists {
            self.ensure_artist_image(id, has_image);
        }
    }

    fn ensure_album_artist_images(&mut self, detail: &claveso_core::protocol::AlbumDetail) {
        let mut ids: Vec<Id> = detail
            .album
            .artists
            .iter()
            .map(|artist| artist.id)
            .collect();
        for artist in detail.tracks.iter().flat_map(|track| &track.artists) {
            if !ids.contains(&artist.id) {
                ids.push(artist.id);
            }
        }
        for id in ids {
            if self.known_artist_has_image(id) != Some(false) {
                self.ensure_artist_image(id, true);
            }
        }
    }

    fn ensure_artist_image(&mut self, id: Id, has_image: bool) {
        if has_image {
            self.covers
                .request(self.core.as_ref(), ImageOwner::Artist, id, COVER_THUMB);
        }
    }

    fn known_artist_has_image(&self, id: Id) -> Option<bool> {
        self.library
            .artists
            .iter()
            .find(|artist| artist.id == id)
            .map(|artist| artist.has_image)
            .or_else(|| {
                self.library.search_results.as_ref().and_then(|results| {
                    results
                        .artists
                        .iter()
                        .find(|artist| artist.id == id)
                        .map(|artist| artist.has_image)
                })
            })
            .or_else(|| {
                self.library
                    .favorites
                    .iter()
                    .find_map(|favorite| match favorite {
                        Favorite::Artist { artist } if artist.id == id => Some(artist.has_image),
                        _ => None,
                    })
            })
            .or_else(|| match &self.library.detail {
                Detail::Artist(detail) if detail.artist.id == id => Some(detail.artist.has_image),
                _ => None,
            })
            .or_else(|| {
                self.library
                    .similar_artists
                    .items
                    .iter()
                    .find(|artist| artist.id == id)
                    .map(|artist| artist.has_image)
            })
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
                self.covers
                    .request(self.core.as_ref(), ImageOwner::Album, id, COVER_THUMB);
            }
        }
    }

    fn ensure_track_cover(&mut self, track: &Track, size: u32) {
        let Some(album_ref) = &track.album else {
            return;
        };
        if album_ref.has_cover {
            self.covers
                .request(self.core.as_ref(), ImageOwner::Album, album_ref.id, size);
        }
    }
}

fn missing_detail_target(route: Route) -> Option<(Route, &'static str)> {
    match route {
        Route::AlbumDetail(_) => Some((Route::Albums, "common.album_missing")),
        Route::ArtistDetail(_) => Some((Route::Artists, "common.artist_missing")),
        Route::PlaylistDetail(_) => Some((Route::Playlists, "common.playlist_missing")),
        Route::SongDetail(_) => Some((Route::Tracks, "common.track_missing")),
        _ => None,
    }
}

fn favorite_key(favorite: &Favorite) -> (u8, Id) {
    match favorite {
        Favorite::Track { track } => (0, track.id),
        Favorite::Album { album } => (1, album.id),
        Favorite::Artist { artist } => (2, artist.id),
    }
}
