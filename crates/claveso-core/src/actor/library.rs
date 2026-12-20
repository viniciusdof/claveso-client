use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use claveso_sdk::protocol::limits::MAX_TRACK_BATCH;
use claveso_sdk::protocol::{
    FavoriteKind, Id, Lyrics, PageQuery, PlaylistDetail, Related, RelatedQuery, SessionState,
    Track, TrackListQuery, Waveform,
};
use tracing::warn;

use super::playlist::playable_queue;
use super::{Apply, CoreActor, QueryDone, Reply};
use crate::playback::next_prefetch_track;
use crate::ports::ServerGateway;
use crate::snapshot::AuthState;
use crate::storage::CoverOwner;
use crate::{Command, CoreError, Event, RequestId};

const MAX_CACHED_TRACKS: u32 = 20_000;
const COVER_REVALIDATE_AFTER_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
const QUEUE_FETCH_RETRY: Duration = Duration::from_secs(1);
const RELATED_RETRY_DELAYS_MS: [u64; 3] = [100, 250, 500];

pub(super) enum TrackFetch {
    Tracks(Vec<Track>),
    Failed,
    Retry,
}

impl CoreActor {
    pub(super) async fn handle_authed_command(&mut self, request_id: RequestId, command: Command) {
        let Some(gateway) = self.active_gateway.clone() else {
            self.emit_error(Some(request_id), CoreError::AuthRequired);
            return;
        };

        if matches!(
            command,
            Command::PlayAlbum { .. } | Command::PlayPlaylist { .. } | Command::PlayQueue { .. }
        ) {
            self.latest_play = Some(request_id);
        }
        if let Some(session_cmd) = self.to_session_command(&command) {
            self.send_connect(Some(request_id), session_cmd).await;
            return;
        }

        match command {
            Command::PlayAlbum {
                album_id,
                start_index,
            } => self.spawn_reply(async move {
                let result = gateway
                    .album(album_id)
                    .await
                    .map(|detail| (detail.tracks, start_index));
                Reply::Play { request_id, result }
            }),
            Command::PlayPlaylist {
                playlist_id,
                start_index,
            } => self.spawn_reply(async move {
                let result = gateway
                    .playlist(playlist_id)
                    .await
                    .and_then(|detail| playable_queue(&detail, start_index));
                Reply::Play { request_id, result }
            }),
            command @ (Command::InviteToSession { .. }
            | Command::AcceptInvitation { .. }
            | Command::DismissInvitation { .. }
            | Command::SetMemberRole { .. }
            | Command::RemoveMember { .. }
            | Command::EndJam
            | Command::LeaveJam) => self.handle_jam_command(request_id, gateway, command),
            command @ (Command::LoadSimilarArtists { .. }
            | Command::LoadArtistTopTracks { .. }
            | Command::LoadSimilarTracks { .. }) => {
                self.handle_related_command(request_id, gateway, &command);
            }
            Command::Autoplay { seed, limit } => {
                self.handle_autoplay(request_id, gateway, seed, limit);
            }
            Command::ExportPlaylist { id } => {
                self.handle_export_playlist(request_id, gateway, id);
            }
            Command::LoadPlaylists { .. }
            | Command::LoadPlaylist { .. }
            | Command::CreatePlaylist { .. }
            | Command::CreateSmartPlaylist { .. }
            | Command::ImportPlaylist { .. }
            | Command::SetPlaylistRules { .. }
            | Command::RenamePlaylist { .. }
            | Command::DeletePlaylist { .. }
            | Command::AddToPlaylist { .. }
            | Command::RemoveFromPlaylist { .. }
            | Command::MoveInPlaylist { .. } => {
                if let Some(lane) = &self.playlist_tx {
                    let _ = lane.send((request_id, command));
                }
            }
            other => self.handle_catalog_command(request_id, gateway, other),
        }
    }

    fn handle_export_playlist(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        id: Id,
    ) {
        self.spawn_query(
            request_id,
            async move { gateway.export_playlist(id).await },
            move |actor, content| {
                actor.shared.emit(&Event::PlaylistExported {
                    request_id,
                    id,
                    content,
                });
            },
        );
    }

    fn handle_autoplay(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        seed: claveso_sdk::protocol::AutoplaySeed,
        limit: Option<u32>,
    ) {
        self.spawn_query(
            request_id,
            async move { gateway.autoplay(seed, limit).await },
            move |actor, result| {
                actor.cache_tracks(&result.tracks);
                actor.shared.emit(&Event::AutoplayCompleted {
                    request_id,
                    tracks: result.tracks,
                });
            },
        );
    }

    fn handle_related_command(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        command: &Command,
    ) {
        let query = RelatedQuery::default();
        match command {
            Command::LoadSimilarArtists { artist_id } => {
                let artist_id = *artist_id;
                self.spawn_related(
                    request_id,
                    gateway,
                    Arc::clone(&self.related_generations[0]),
                    move |gateway| {
                        let query = query.clone();
                        async move { gateway.similar_artists(artist_id, &query).await }
                    },
                    move |request_id, related| Event::SimilarArtistsLoaded {
                        request_id,
                        artist_id,
                        related,
                    },
                );
            }
            Command::LoadArtistTopTracks { artist_id } => {
                let artist_id = *artist_id;
                self.spawn_related(
                    request_id,
                    gateway,
                    Arc::clone(&self.related_generations[1]),
                    move |gateway| {
                        let query = query.clone();
                        async move { gateway.top_tracks(artist_id, &query).await }
                    },
                    move |request_id, related| Event::ArtistTopTracksLoaded {
                        request_id,
                        artist_id,
                        related,
                    },
                );
            }
            Command::LoadSimilarTracks { track_id } => {
                let track_id = *track_id;
                self.spawn_related(
                    request_id,
                    gateway,
                    Arc::clone(&self.related_generations[2]),
                    move |gateway| {
                        let query = query.clone();
                        async move { gateway.similar_tracks(track_id, &query).await }
                    },
                    move |request_id, related| Event::SimilarTracksLoaded {
                        request_id,
                        track_id,
                        related,
                    },
                );
            }
            _ => {}
        }
    }

    fn spawn_related<T, F, Fut, E>(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        generation: Arc<AtomicU64>,
        fetch: F,
        make_event: E,
    ) where
        T: Send + 'static,
        F: Fn(Arc<dyn ServerGateway>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Related<T>, CoreError>> + Send,
        E: Fn(RequestId, Related<T>) -> Event + Send + 'static,
    {
        let tx = self.query_tx.clone();
        let epoch = self.gateway_epoch;
        let mine = generation.fetch_add(1, Ordering::SeqCst) + 1;
        let in_flight = self.shared.track_reply();
        tokio::spawn(async move {
            let mut attempt = 0;
            loop {
                if generation.load(Ordering::SeqCst) != mine {
                    return;
                }
                let result = fetch(Arc::clone(&gateway)).await;
                if generation.load(Ordering::SeqCst) != mine {
                    return;
                }
                match result {
                    Ok(related) => {
                        let pending = related.pending;
                        let event = make_event(request_id, related);
                        let guard = Arc::clone(&generation);
                        let apply: Apply = Box::new(move |actor| {
                            if guard.load(Ordering::SeqCst) == mine {
                                actor.shared.emit(&event);
                            }
                        });
                        if tx
                            .send(QueryDone {
                                epoch,
                                reply: Reply::Apply(apply),
                                in_flight: Some(Arc::clone(&in_flight)),
                            })
                            .is_err()
                        {
                            return;
                        }
                        if !pending {
                            return;
                        }
                        let Some(delay) = RELATED_RETRY_DELAYS_MS.get(attempt).copied() else {
                            return;
                        };
                        attempt += 1;
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                    }
                    Err(err) => {
                        let guard = Arc::clone(&generation);
                        let apply: Apply = Box::new(move |actor| {
                            if guard.load(Ordering::SeqCst) == mine {
                                actor.emit_error(Some(request_id), err);
                            }
                        });
                        let _ = tx.send(QueryDone {
                            epoch,
                            reply: Reply::Apply(apply),
                            in_flight: Some(Arc::clone(&in_flight)),
                        });
                        return;
                    }
                }
            }
        });
    }

    fn handle_catalog_command(
        &mut self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        command: Command,
    ) {
        match command {
            Command::LoadArtists { query } => self.spawn_query(
                request_id,
                async move { gateway.artists(&query).await },
                move |actor, page| {
                    actor
                        .shared
                        .emit(&Event::ArtistsLoaded { request_id, page });
                },
            ),
            Command::LoadArtist { id } => self.spawn_query(
                request_id,
                async move { gateway.artist(id).await },
                move |actor, detail| {
                    actor.shared.emit(&Event::ArtistLoaded {
                        request_id,
                        detail: Box::new(detail),
                    });
                },
            ),
            Command::LoadAlbums { query } => self.spawn_query(
                request_id,
                async move { gateway.albums(&query).await },
                move |actor, page| actor.shared.emit(&Event::AlbumsLoaded { request_id, page }),
            ),
            Command::LoadTracks { query } => {
                self.handle_load_tracks(request_id, gateway, query);
            }
            Command::LoadGenres => self.handle_load_genres(request_id, gateway),
            Command::LoadFavorites { query } => {
                self.handle_load_favorites(request_id, gateway, query);
            }
            Command::LoadAlbum { id } => self.spawn_query(
                request_id,
                async move { gateway.album(id).await },
                move |actor, detail| {
                    actor.cache_tracks(&detail.tracks);
                    actor.shared.emit(&Event::AlbumLoaded {
                        request_id,
                        detail: Box::new(detail),
                    });
                },
            ),
            Command::LoadTrack { id } => self.spawn_query(
                request_id,
                async move { gateway.track(id).await },
                move |actor, track| {
                    actor.cache_tracks(std::slice::from_ref(&track));
                    actor.shared.emit(&Event::TrackLoaded {
                        request_id,
                        track: Box::new(track),
                    });
                },
            ),
            Command::Search { query } => self.spawn_query(
                request_id,
                async move {
                    let results = gateway.search(&query).await?;
                    Ok((query.q, results))
                },
                move |actor, (query, results)| {
                    actor.cache_tracks(&results.tracks);
                    actor.shared.emit(&Event::SearchCompleted {
                        request_id,
                        query,
                        results: Box::new(results),
                    });
                },
            ),
            command @ (Command::LoadCover { .. } | Command::LoadArtistImage { .. }) => {
                self.handle_image_command(request_id, gateway, &command);
            }
            Command::LoadLyrics { track_id } => self.spawn_query(
                request_id,
                async move { gateway.lyrics(track_id).await },
                move |actor, lyrics| {
                    actor.set_lyrics_if_current(track_id, lyrics.as_ref());
                    actor.shared.emit(&Event::LyricsLoaded {
                        request_id,
                        track_id,
                        lyrics,
                    });
                },
            ),
            Command::SetFavorite { kind, id, favorite } => {
                self.handle_set_favorite(request_id, gateway, kind, id, favorite);
            }
            Command::LoadHistory { query } => self.spawn_query(
                request_id,
                async move { gateway.history(&query).await },
                move |actor, page| {
                    actor
                        .shared
                        .emit(&Event::HistoryLoaded { request_id, page });
                },
            ),
            _ => {}
        }
    }

    fn handle_load_tracks(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        query: TrackListQuery,
    ) {
        self.spawn_query(
            request_id,
            async move { gateway.tracks_page(&query).await },
            move |actor, page| {
                actor.shared.emit(&Event::TracksLoaded { request_id, page });
            },
        );
    }

    fn handle_load_genres(&self, request_id: RequestId, gateway: Arc<dyn ServerGateway>) {
        self.spawn_query(
            request_id,
            async move { gateway.genres().await },
            move |actor, genres| {
                actor
                    .shared
                    .emit(&Event::GenresLoaded { request_id, genres });
            },
        );
    }

    fn handle_load_favorites(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        query: PageQuery,
    ) {
        self.spawn_query(
            request_id,
            async move { gateway.favorites(&query).await },
            move |actor, page| {
                actor
                    .shared
                    .emit(&Event::FavoritesLoaded { request_id, page });
            },
        );
    }

    fn handle_set_favorite(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        kind: FavoriteKind,
        id: Id,
        favorite: bool,
    ) {
        self.spawn_query(
            request_id,
            async move {
                gateway.set_favorite(kind, id, favorite).await?;
                Ok((kind, id, favorite))
            },
            move |actor, (kind, id, favorite)| {
                actor.apply_favorite(kind, id, favorite);
                actor.shared.emit(&Event::FavoriteChanged {
                    request_id,
                    kind,
                    id,
                    favorite,
                });
            },
        );
    }

    fn handle_image_command(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        command: &Command,
    ) {
        match command {
            Command::LoadCover { album_id, size } => {
                self.handle_load_image(request_id, gateway, CoverOwner::Album, *album_id, *size);
            }
            Command::LoadArtistImage { artist_id, size } => {
                self.handle_load_image(request_id, gateway, CoverOwner::Artist, *artist_id, *size);
            }
            _ => {}
        }
    }

    fn emit_image_ready(
        &self,
        request_id: RequestId,
        owner: CoverOwner,
        id: Id,
        size: Option<u32>,
        path: std::path::PathBuf,
    ) {
        let event = match owner {
            CoverOwner::Album => Event::CoverReady {
                request_id,
                album_id: id,
                size,
                path,
            },
            CoverOwner::Artist => Event::ArtistImageReady {
                request_id,
                artist_id: id,
                size,
                path,
            },
        };
        self.shared.emit(&event);
    }

    fn handle_load_image(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        owner: CoverOwner,
        id: Id,
        size: Option<u32>,
    ) {
        let Some(profile) = &self.active_profile else {
            self.emit_error(Some(request_id), CoreError::AuthRequired);
            return;
        };
        let cached = match self.store.get_cover(&profile.id, owner, id, size) {
            Ok(cached) => cached,
            Err(err) => {
                self.emit_error(Some(request_id), err);
                return;
            }
        };
        let now = self.clock.now_ms();
        if let Some(cached) = &cached
            && now.saturating_sub(cached.last_accessed) < COVER_REVALIDATE_AFTER_MS
        {
            let _ = self.store.touch_cover(&profile.id, owner, id, size, now);
            self.emit_image_ready(request_id, owner, id, size, cached.path.clone());
            return;
        }

        let etag = cached.as_ref().and_then(|cached| cached.etag.clone());
        let fallback = cached.map(|cached| cached.path);
        let has_fallback = fallback.is_some();
        let profile_id = profile.id.clone();
        self.spawn_query(
            request_id,
            async move {
                let fetched = match owner {
                    CoverOwner::Album => gateway.album_cover(id, size, etag.as_deref()).await,
                    CoverOwner::Artist => gateway.artist_image(id, size, etag.as_deref()).await,
                };
                match fetched {
                    Ok(payload) => Ok(payload),
                    Err(_) if has_fallback => Ok(None),
                    Err(err) => Err(err),
                }
            },
            move |actor, payload| {
                if let Some(payload) = payload {
                    let stored = actor.store.put_cover(
                        &profile_id,
                        owner,
                        id,
                        size,
                        &crate::storage::CoverImage {
                            content_type: &payload.content_type,
                            bytes: &payload.bytes,
                            etag: payload.etag.as_deref(),
                        },
                        actor.clock.now_ms(),
                    );
                    match stored {
                        Ok(path) => actor.emit_image_ready(request_id, owner, id, size, path),
                        Err(err) => actor.emit_error(Some(request_id), err),
                    }
                    return;
                }
                let _ = actor
                    .store
                    .touch_cover(&profile_id, owner, id, size, actor.clock.now_ms());
                match fallback {
                    Some(path) => actor.emit_image_ready(request_id, owner, id, size, path),
                    None => actor.emit_error(
                        Some(request_id),
                        CoreError::NotFound(match owner {
                            CoverOwner::Album => "cover".to_owned(),
                            CoverOwner::Artist => "artist image".to_owned(),
                        }),
                    ),
                }
            },
        );
    }

    fn apply_favorite(&self, kind: FavoriteKind, id: Id, favorite: bool) {
        if kind != FavoriteKind::Track {
            return;
        }
        self.shared.update_snapshot(|snapshot| {
            if let Some(track) = snapshot
                .now_playing
                .track
                .as_mut()
                .filter(|track| track.id == id)
            {
                track.favorite = favorite;
            }
            if let Some(track) = Arc::make_mut(&mut snapshot.queue_tracks).get_mut(&id) {
                track.favorite = favorite;
            }
        });
    }

    fn set_waveform_if_current(&self, track_id: Id, waveform: &Waveform) {
        if !self.settings.current().waveform() {
            return;
        }
        let is_current = self
            .shared
            .snapshot_arc()
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        if is_current {
            self.shared.update_snapshot(|snapshot| {
                snapshot.now_playing.waveform = Some(waveform.clone());
            });
        }
    }

    fn set_lyrics_if_current(&self, track_id: Id, lyrics: Option<&Lyrics>) {
        let is_current = self
            .shared
            .snapshot_arc()
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        if is_current {
            self.shared.update_snapshot(|snapshot| {
                snapshot.now_playing.lyrics = lyrics.cloned();
            });
        }
    }

    pub(super) fn emit_playlist_loaded(&mut self, request_id: RequestId, detail: PlaylistDetail) {
        let tracks: Vec<Track> = detail
            .entries
            .iter()
            .filter_map(|e| e.track.clone())
            .collect();
        self.cache_tracks(&tracks);
        self.shared.emit(&Event::PlaylistLoaded {
            request_id,
            detail: Box::new(detail),
        });
    }

    pub(super) fn sync_now_playing(&self, track_id: Id) {
        let snapshot = self.shared.snapshot_arc();
        let already_loaded = snapshot
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        let track = snapshot.queue_tracks.get(&track_id).cloned();
        if already_loaded && track.is_some() {
            return;
        }
        let has_lyrics = track.as_ref().is_some_and(|t| t.has_lyrics);
        self.shared.update_snapshot(|snap| {
            snap.now_playing.track = track;
            snap.now_playing.lyrics = None;
            snap.now_playing.waveform = None;
        });
        if let Some(gateway) = self.active_gateway.clone().filter(|_| has_lyrics) {
            self.spawn_reply(async move {
                let lyrics = gateway.lyrics(track_id).await;
                Reply::Apply(Box::new(move |actor: &mut Self| {
                    if let Ok(lyrics) = lyrics {
                        actor.set_lyrics_if_current(track_id, lyrics.as_ref());
                    }
                }))
            });
        }
        self.request_waveform(track_id);
    }

    pub(super) fn request_waveform(&self, track_id: Id) {
        let snapshot = self.shared.snapshot_arc();
        let analysis = matches!(
            &snapshot.auth,
            AuthState::SignedIn { server_info, .. } if server_info.features.analysis
        );
        let current = snapshot
            .now_playing
            .track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        if !analysis || !current || !self.settings.current().waveform() {
            return;
        }
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        self.spawn_reply(async move {
            let waveform = gateway.waveform(track_id).await;
            Reply::Apply(Box::new(move |actor: &mut Self| {
                if let Ok(Some(waveform)) = waveform {
                    actor.set_waveform_if_current(track_id, &waveform);
                }
            }))
        });
    }

    pub(super) async fn resolve_priority_tracks(
        &self,
        session: &SessionState,
        current_track_id: Option<Id>,
    ) {
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let existing = self.shared.snapshot_arc().queue_tracks.clone();
        let mut priority = Vec::new();
        if let Some(id) = current_track_id
            && !existing.contains_key(&id)
        {
            priority.push(id);
        }
        if let Some((_, next_id)) = next_prefetch_track(session)
            && !existing.contains_key(&next_id)
            && !priority.contains(&next_id)
        {
            priority.push(next_id);
        }
        if priority.is_empty() {
            return;
        }

        let mut fetched = Vec::new();
        let mut missing = Vec::new();
        for track_id in priority {
            match self.load_cached::<Track>("track", &track_id.to_string()) {
                Some(cached) => fetched.push(cached),
                None => missing.push(track_id),
            }
        }
        if !missing.is_empty()
            && let Ok(tracks) = gateway.tracks(&missing).await
        {
            fetched.extend(tracks);
        }
        self.cache_tracks(&fetched);
    }

    pub(super) fn on_track_fetch(&mut self, message: TrackFetch) {
        match message {
            TrackFetch::Tracks(tracks) => self.cache_tracks(&tracks),
            TrackFetch::Failed => {
                self.last_queue_fetch = None;
                let tx = self.tracks_tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(QUEUE_FETCH_RETRY).await;
                    let _ = tx.send(TrackFetch::Retry).await;
                });
            }
            TrackFetch::Retry => {
                let queue = self.shared.snapshot_arc().connect.session.queue.clone();
                self.spawn_remaining_queue_fetch(&queue);
            }
        }
    }

    pub(super) fn spawn_remaining_queue_fetch(&mut self, queue: &[Id]) {
        let key = queue_fetch_key(self.gateway_epoch, queue);
        if self.last_queue_fetch == Some(key) {
            return;
        }
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let existing = self.shared.snapshot_arc().queue_tracks.clone();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        for &track_id in queue {
            if existing.contains_key(&track_id) || !seen.insert(track_id) {
                continue;
            }
            missing.push(track_id);
        }
        if missing.is_empty() {
            self.last_queue_fetch = Some(key);
            return;
        }
        let cached = self.load_cached_tracks(&missing);
        if !cached.is_empty() {
            let tracks: Vec<Track> = cached.values().cloned().collect();
            self.cache_tracks(&tracks);
        }
        let missing: Vec<Id> = missing
            .into_iter()
            .filter(|id| !cached.contains_key(id))
            .collect();
        self.last_queue_fetch = Some(key);
        if missing.is_empty() {
            return;
        }
        let tx = self.tracks_tx.clone();
        self.queue_fetch_task = Some(tokio::spawn(async move {
            let mut batch = Vec::new();
            let mut failed = false;
            for chunk in missing.chunks(MAX_TRACK_BATCH) {
                match gateway.tracks(chunk).await {
                    Ok(tracks) => {
                        batch.extend(tracks);
                        if batch.len() >= 16
                            && tx
                                .send(TrackFetch::Tracks(std::mem::take(&mut batch)))
                                .await
                                .is_err()
                        {
                            return;
                        }
                    }
                    Err(err) => {
                        warn!(%err, "failed to fetch queue track metadata");
                        failed = true;
                        break;
                    }
                }
            }
            if !batch.is_empty() && tx.send(TrackFetch::Tracks(batch)).await.is_err() {
                return;
            }
            if failed {
                let _ = tx.send(TrackFetch::Failed).await;
            }
        }));
    }

    fn load_cached_tracks(&self, ids: &[Id]) -> HashMap<Id, Track> {
        let Some(profile) = &self.active_profile else {
            return HashMap::new();
        };
        let keys: Vec<String> = ids.iter().map(ToString::to_string).collect();
        let entries = match self
            .store
            .get_metadata_many::<Track>(&profile.id, "track", &keys)
        {
            Ok(entries) => entries,
            Err(err) => {
                warn!(%err, "failed to load cached tracks");
                return HashMap::new();
            }
        };
        let mut out = HashMap::new();
        for &id in ids {
            if let Some(track) = entries.get(&id.to_string()) {
                out.insert(id, track.clone());
            }
        }
        out
    }

    pub(super) fn cache_tracks(&self, tracks: &[Track]) {
        if tracks.is_empty() {
            return;
        }
        for track in tracks {
            self.store_cached("track", &track.id.to_string(), track);
        }
        if let Err(err) = self.store.trim_metadata(MAX_CACHED_TRACKS) {
            warn!(error = %err, "failed to trim the metadata cache");
        }
        self.shared.update_snapshot(|snapshot| {
            let queue_tracks = Arc::make_mut(&mut snapshot.queue_tracks);
            for track in tracks {
                queue_tracks.insert(track.id, track.clone());
            }
        });
    }

    fn store_cached<T: serde::Serialize>(&self, kind: &str, item_id: &str, value: &T) {
        if let Some(profile) = &self.active_profile {
            let _ = self
                .store
                .put_metadata(&profile.id, kind, item_id, value, self.clock.now_ms());
        }
    }

    fn load_cached<T: serde::de::DeserializeOwned>(&self, kind: &str, item_id: &str) -> Option<T> {
        let profile = self.active_profile.as_ref()?;
        self.store
            .get_metadata(&profile.id, kind, item_id)
            .ok()
            .flatten()
    }
}

fn queue_fetch_key(epoch: u64, queue: &[Id]) -> (u64, u64) {
    let mut hasher = DefaultHasher::new();
    queue.hash(&mut hasher);
    (epoch, hasher.finish())
}
