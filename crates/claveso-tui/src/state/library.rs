use std::collections::HashSet;

use claveso_core::protocol::{
    Favorite, FavoriteKind, Id, Page, PlaylistDetail, SearchQuery, Track,
};
use claveso_core::{
    AuthState, Command, CoreError, Event, RequestId, absorb_page, absorb_search, album_query,
    artist_query, next_page_offset, next_search_offset, page_query,
};

use super::{
    AppState, Banner, Detail, Library, Modal, Pending, RelatedSection, Route, SEARCH_LIMIT,
};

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
            self.data_version = self.data_version.wrapping_add(1);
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

    pub(crate) fn apply_event(&mut self, event: Event) {
        self.data_version = self.data_version.wrapping_add(1);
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
                        query: album_query(&self.library.filter, Some(offset)),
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
                        query: artist_query(&self.library.filter, Some(offset)),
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
            Event::TracksLoaded { page, .. } => self.absorb_tracks(page),
            Event::FavoritesLoaded { page, .. } => self.absorb_favorites(page),
            other => return Some(other),
        }
        None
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
        self.maybe_load_more_tracks();
    }

    fn absorb_favorites(&mut self, page: Page<Favorite>) {
        let tracks: Vec<Track> = page
            .items
            .iter()
            .filter_map(|item| match item {
                Favorite::Track { track } => Some(track.clone()),
                Favorite::Album { .. } | Favorite::Artist { .. } => None,
            })
            .collect();
        absorb_page(
            &mut self.library.favorites,
            &mut self.library.favorites_total,
            &mut self.library.favorites_cursor,
            page,
        );
        let mut seen = HashSet::new();
        self.library
            .favorites
            .retain(|item| seen.insert(favorite_key(item)));
        self.remember_tracks(&tracks);
    }

    fn handle_jam_updated(&mut self) {
        self.set_banner(Banner::Info(self.locale().t("common.jam_updated").into()));
    }

    fn remove_playlist(&mut self, id: Id) {
        let before = self.library.playlists.len();
        self.library.playlists.retain(|p| p.id != id);
        let removed = i64::try_from(before - self.library.playlists.len()).unwrap_or(0);
        self.library.playlists_total = self.library.playlists_total.saturating_sub(removed);
        self.forget_route(Route::PlaylistDetail(id));
        self.set_banner(Banner::Info(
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
            Event::CoverReady { .. } | Event::ArtistImageReady { .. } => None,
            other => Some(other),
        }
    }

    fn apply_ui_event(&mut self, event: Event) {
        let Some(event) = self.apply_related_event(event) else {
            return;
        };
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
            Event::GenresLoaded { genres, .. } => {
                self.library.genres = genres;
            }
            Event::JamUpdated { .. } => self.handle_jam_updated(),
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
            Event::SearchCompleted {
                request_id,
                query,
                results,
            } => {
                if self.pending.search != Some(request_id) {
                    return;
                }
                let page = *results;
                self.remember_tracks(&page.tracks);
                self.search_query = query;
                if self.search_offset == 0 {
                    self.library.search_results = Some(page.clone());
                } else if let Some(existing) = &mut self.library.search_results {
                    absorb_search(existing, page.clone());
                } else {
                    self.library.search_results = Some(page.clone());
                }
                self.search_next = next_search_offset(self.search_offset, SEARCH_LIMIT, &page);
            }
            Event::PlaylistLoaded { detail, .. } => self.apply_playlist_detail(detail),
            Event::PlaylistUpdated { request_id, detail } => {
                self.apply_playlist_detail(detail);
                self.finish_smart_update(request_id);
                self.set_banner(Banner::Info(
                    self.locale().t("common.playlist_updated").into(),
                ));
            }
            Event::PlaylistDeleted { id, .. } => self.remove_playlist(id),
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
                    self.set_banner(Banner::Info(self.locale().t("common.signed_in").into()));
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
        match std::fs::write(&path, content) {
            Ok(()) => self.set_banner(Banner::Info(
                l.t("common.playlist_exported").arg("path", display).into(),
            )),
            Err(_) => self.set_banner(Banner::Error(
                l.t("common.playlist_export_failed")
                    .arg("path", display)
                    .into(),
            )),
        }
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
        self.set_banner(Banner::Info(message));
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
            self.set_banner(Banner::Error(self.locale().t(key).into()));
            return;
        }
        self.set_banner(Banner::Error(error.message(self.locale())));
    }

    fn apply_favorite(&mut self, kind: FavoriteKind, id: Id, favorite: bool) {
        match kind {
            FavoriteKind::Track => self.patch_track_favorite(id, favorite),
            FavoriteKind::Album => self.patch_album_favorite(id, favorite),
            FavoriteKind::Artist => self.patch_artist_favorite(id, favorite),
        }
        for item in &mut self.library.favorites {
            match item {
                Favorite::Track { track } if track.id == id && kind == FavoriteKind::Track => {
                    track.favorite = favorite;
                }
                Favorite::Album { album } if album.id == id && kind == FavoriteKind::Album => {
                    album.favorite = favorite;
                }
                Favorite::Artist { artist } if artist.id == id && kind == FavoriteKind::Artist => {
                    artist.favorite = favorite;
                }
                _ => {}
            }
        }
    }

    fn patch_track_favorite(&mut self, id: Id, favorite: bool) {
        if let Some(track) = self.library.track_cache.get_mut(&id) {
            track.favorite = favorite;
        }
        for track in self
            .library
            .tracks
            .iter_mut()
            .filter(|track| track.id == id)
        {
            track.favorite = favorite;
        }
        match &mut self.library.detail {
            Detail::Album(detail) => {
                for track in &mut detail.tracks {
                    if track.id == id {
                        track.favorite = favorite;
                    }
                }
            }
            Detail::Playlist(detail) => {
                for entry in &mut detail.entries {
                    if let Some(track) = &mut entry.track
                        && track.id == id
                    {
                        track.favorite = favorite;
                    }
                }
            }
            Detail::None | Detail::Artist(_) => {}
        }
        if let Some(results) = &mut self.library.search_results {
            for track in &mut results.tracks {
                if track.id == id {
                    track.favorite = favorite;
                }
            }
        }
        for entry in &mut self.library.history {
            if let Some(track) = &mut entry.track
                && track.id == id
            {
                track.favorite = favorite;
            }
        }
    }

    fn patch_album_favorite(&mut self, id: Id, favorite: bool) {
        for album in &mut self.library.albums {
            if album.id == id {
                album.favorite = favorite;
            }
        }
        match &mut self.library.detail {
            Detail::Album(detail) => {
                if detail.album.id == id {
                    detail.album.favorite = favorite;
                }
            }
            Detail::Artist(detail) => {
                for album in &mut detail.albums {
                    if album.id == id {
                        album.favorite = favorite;
                    }
                }
            }
            Detail::None | Detail::Playlist(_) => {}
        }
        if let Some(results) = &mut self.library.search_results {
            for album in &mut results.albums {
                if album.id == id {
                    album.favorite = favorite;
                }
            }
        }
    }

    fn patch_artist_favorite(&mut self, id: Id, favorite: bool) {
        for artist in &mut self.library.artists {
            if artist.id == id {
                artist.favorite = favorite;
            }
        }
        if let Detail::Artist(detail) = &mut self.library.detail
            && detail.artist.id == id
        {
            detail.artist.favorite = favorite;
        }
        if let Some(results) = &mut self.library.search_results {
            for artist in &mut results.artists {
                if artist.id == id {
                    artist.favorite = favorite;
                }
            }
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

    pub(crate) fn load_more_search(&mut self) {
        let Some(offset) = self.search_next else {
            return;
        };
        if self.search_query.is_empty() {
            return;
        }
        self.search_offset = offset;
        self.search_next = None;
        self.pending.search = Some(self.request(Command::Search {
            query: SearchQuery {
                q: self.search_query.clone(),
                limit: Some(SEARCH_LIMIT),
                library_id: None,
                offset: Some(offset),
            },
        }));
    }

    fn reset_library(&mut self) {
        self.library = Library::default();
        self.pending = Pending {
            sign_in: self.pending.sign_in.take(),
            ..Pending::default()
        };
        self.reset_smart();
        self.export_target = None;
        self.history_stack.clear();
        self.route = Route::Home;
        self.selected = 0;
        self.search_query.clear();
        self.search_offset = 0;
        self.search_next = None;
        self.popover = None;
    }

    fn remember_tracks(&mut self, tracks: &[Track]) {
        for track in tracks {
            self.library.track_cache.insert(track.id, track.clone());
        }
    }
}

fn favorite_key(item: &Favorite) -> (&'static str, Id) {
    match item {
        Favorite::Track { track } => (FavoriteKind::Track.as_str(), track.id),
        Favorite::Album { album } => (FavoriteKind::Album.as_str(), album.id),
        Favorite::Artist { artist } => (FavoriteKind::Artist.as_str(), artist.id),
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
