use std::collections::HashMap;
use std::sync::Arc;

use claveso_sdk::protocol::limits::MAX_TRACK_BATCH;
use claveso_sdk::protocol::{Id, Lyrics, PlaylistDetail, SessionState, Track};
use tracing::warn;

use super::playlist::playable_queue;
use super::{CoreActor, Reply};
use crate::clock::now_unix_ms;
use crate::playback::next_prefetch_track;
use crate::ports::ServerGateway;
use crate::{Command, CoreError, Event, RequestId};

const MAX_CACHED_TRACKS: u32 = 20_000;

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
            Command::LoadPlaylists { .. }
            | Command::LoadPlaylist { .. }
            | Command::CreatePlaylist { .. }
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
            Command::LoadCover { album_id, size } => {
                self.handle_load_cover(request_id, gateway, album_id, size);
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

    fn handle_load_cover(
        &self,
        request_id: RequestId,
        gateway: Arc<dyn ServerGateway>,
        album_id: Id,
        size: Option<u32>,
    ) {
        let Some(profile) = &self.active_profile else {
            self.emit_error(Some(request_id), CoreError::AuthRequired);
            return;
        };
        match self
            .store
            .get_cover(&profile.id, album_id, size, now_unix_ms())
        {
            Ok(Some(path)) => self.shared.emit(&Event::CoverReady {
                request_id,
                album_id,
                size,
                path,
            }),
            Err(err) => self.emit_error(Some(request_id), err),
            Ok(None) => self.spawn_query(
                request_id,
                async move { gateway.album_cover(album_id, size).await },
                move |actor, payload| {
                    let stored = actor
                        .active_profile
                        .as_ref()
                        .ok_or(CoreError::AuthRequired)
                        .and_then(|profile| {
                            actor.store.put_cover(
                                &profile.id,
                                album_id,
                                size,
                                &payload.content_type,
                                &payload.bytes,
                                now_unix_ms(),
                            )
                        });
                    match stored {
                        Ok(path) => actor.shared.emit(&Event::CoverReady {
                            request_id,
                            album_id,
                            size,
                            path,
                        }),
                        Err(err) => actor.emit_error(Some(request_id), err),
                    }
                },
            ),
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

    pub(super) fn spawn_remaining_queue_fetch(&mut self, queue: &[Id]) {
        if let Some(task) = self.queue_fetch_task.take() {
            task.abort();
        }
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        let existing = self.shared.snapshot_arc().queue_tracks.clone();
        let mut cached_hits = Vec::new();
        let mut missing = Vec::new();
        for &track_id in queue {
            if existing.contains_key(&track_id) || missing.contains(&track_id) {
                continue;
            }
            if let Some(cached) = self.load_cached::<Track>("track", &track_id.to_string()) {
                cached_hits.push(cached);
            } else {
                missing.push(track_id);
            }
        }
        if !cached_hits.is_empty() {
            self.cache_tracks(&cached_hits);
        }
        if missing.is_empty() {
            return;
        }
        let tx = self.tracks_tx.clone();
        self.queue_fetch_task = Some(tokio::spawn(async move {
            let mut batch = Vec::new();
            for chunk in missing.chunks(MAX_TRACK_BATCH) {
                if let Ok(tracks) = gateway.tracks(chunk).await {
                    batch.extend(tracks);
                    if batch.len() >= 16 && tx.send(std::mem::take(&mut batch)).await.is_err() {
                        return;
                    }
                }
            }
            if !batch.is_empty() {
                let _ = tx.send(batch).await;
            }
        }));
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
            let mut next: HashMap<Id, Track> = (*snapshot.queue_tracks).clone();
            for track in tracks {
                next.insert(track.id, track.clone());
            }
            snapshot.queue_tracks = Arc::new(next);
        });
    }

    fn store_cached<T: serde::Serialize>(&self, kind: &str, item_id: &str, value: &T) {
        if let Some(profile) = &self.active_profile {
            let _ = self
                .store
                .put_metadata(&profile.id, kind, item_id, value, now_unix_ms());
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
