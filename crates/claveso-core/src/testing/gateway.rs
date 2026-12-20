use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistListQuery, AutoplayResult, AutoplaySeed,
    CurrentUser, Favorite, FavoriteKind, HistoryEntry, HistoryReceipt, Id, Invitation, Invitations,
    ListQuery, Lyrics, MemberRole, NewHistoryEntry, Page, PageQuery, Playback, Playlist,
    PlaylistDetail, Related, RelatedQuery, SearchQuery, SearchResults, ServerFeatures, ServerInfo,
    SessionMember, SignInResponse, SmartRules, Track, TrackListQuery, TranscodeProfile,
    UserListenRule, Waveform,
};
use claveso_sdk::{ConnectState, ConnectStatus as SdkConnectStatus, PlaybackOptions};
use tokio::sync::watch;

use super::audio::FakeConnect;
use super::server::{FakeServer, RelatedResponse, page};
use super::{FAKE_COVER_ETAG, FAKE_TOKEN, playlist, renumber};
use crate::ports::{
    AudioStreamReader, CoverPayload, GatewayConnect, GatewayFactory, ServerGateway,
};
use crate::{AudioSource, CoreError, PlaylistExt};

pub(super) struct FakeGatewayFactory(pub(super) Arc<FakeServer>);

impl GatewayFactory for FakeGatewayFactory {
    fn build(
        &self,
        _base_url: &str,
        _token: Option<&str>,
    ) -> Result<Arc<dyn ServerGateway>, CoreError> {
        Ok(Arc::new(FakeGateway(Arc::clone(&self.0))))
    }
}

struct FakeGateway(Arc<FakeServer>);

fn empty_related<T>() -> Related<T> {
    Related {
        items: Vec::new(),
        sources: Vec::new(),
        pending: false,
    }
}

#[async_trait]
impl ServerGateway for FakeGateway {
    async fn info(&self) -> Result<ServerInfo, CoreError> {
        if self.0.fail_info.load(Ordering::SeqCst) {
            return Err(CoreError::Disconnected("fake info unavailable".to_owned()));
        }
        Ok(ServerInfo {
            name: "claveso".to_owned(),
            version: "0.1.0".to_owned(),
            api_version: "v1".to_owned(),
            connect_protocol_version: 1,
            transcode_profiles: self.0.transcode_profiles(),
            cover_sizes: vec![256, 512],
            connectors: self.0.fixtures.connectors.clone(),
            features: ServerFeatures {
                connect: true,
                transcoding: self.0.transcoding.load(Ordering::SeqCst),
                openapi: true,
                analysis: self.0.analysis.load(Ordering::SeqCst),
                shared_devices: true,
                jam: true,
            },
        })
    }

    async fn sign_in(
        &self,
        username: &str,
        _password: &str,
        _device_name: &str,
    ) -> Result<SignInResponse, CoreError> {
        Ok(SignInResponse {
            token: FAKE_TOKEN.to_owned(),
            device_id: self.0.fixtures.device_id,
            user: CurrentUser {
                id: Id::from(1),
                username: username.to_owned(),
                is_admin: false,
                device_id: Id::from(1),
            },
        })
    }

    async fn me(&self) -> Result<CurrentUser, CoreError> {
        Ok(CurrentUser {
            id: Id::from(1),
            username: self.0.fixtures.username.clone(),
            is_admin: false,
            device_id: Id::from(1),
        })
    }

    async fn sign_out(&self) -> Result<(), CoreError> {
        self.0.signed_out.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn connect(&self, player: bool) -> Result<Box<dyn GatewayConnect>, CoreError> {
        let fixtures = &self.0.fixtures;
        let devices = fixtures
            .devices
            .iter()
            .cloned()
            .map(|mut d| {
                if d.id == fixtures.device_id {
                    d.player = player;
                }
                d
            })
            .collect();
        let invitations = self.0.jam_invitations();
        let (tx, _rx) = watch::channel(ConnectState {
            status: SdkConnectStatus::Connected,
            device_id: fixtures.device_id,
            session: fixtures.session.clone(),
            devices,
            invitations,
            clock_offset_ms: 0,
        });
        if let Ok(mut guard) = self.0.connect_tx.lock() {
            *guard = Some(tx.clone());
        }
        Ok(Box::new(FakeConnect {
            tx,
            clock: self.0.clock.lock().map_or_default(|clock| clock.clone()),
            commands: Arc::clone(&self.0.connect_commands),
        }))
    }

    async fn invite(&self, username: &str, role: MemberRole) -> Result<Invitation, CoreError> {
        if self.0.rate_limit_invites.load(Ordering::SeqCst) {
            return Err(CoreError::RateLimited {
                retry_after: Some(Duration::from_secs(60)),
            });
        }
        let id = Id::from(self.0.next_invitation_id.fetch_add(1, Ordering::SeqCst));
        let session_id = self
            .0
            .connect_tx
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|tx| tx.borrow().session.id))
            .unwrap_or_else(|| self.0.fixtures.session.id);
        let invitation = Invitation {
            id,
            session_id,
            from: self.0.fixtures.username.clone(),
            to: username.to_owned(),
            role,
            expires_at_ms: i64::MAX,
        };
        self.0.update_jam_invitations(|invitations| {
            invitations.sent.push(invitation.clone());
        });
        self.0.record_jam(format!("invite:{username}:{role:?}"));
        Ok(invitation)
    }

    async fn invitations(&self) -> Result<Invitations, CoreError> {
        if self.0.fail_invitations.load(Ordering::SeqCst) {
            return Err(CoreError::Storage("invitations unavailable".to_owned()));
        }
        Ok(self.0.jam_invitations())
    }

    async fn accept_invitation(&self, id: Id) -> Result<(), CoreError> {
        let mut accepted = None;
        self.0.update_jam_invitations(|invitations| {
            if let Some(index) = invitations
                .received
                .iter()
                .position(|invitation| invitation.id == id)
            {
                accepted = Some(invitations.received.remove(index));
            }
        });
        if let Some(invitation) = accepted
            && let Ok(guard) = self.0.connect_tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            let username = self.0.fixtures.username.clone();
            tx.send_modify(|state| {
                state.session.id = invitation.session_id;
                state.session.seq += 1;
                state.session.queue.clear();
                state.session.playback = Playback::Stopped;
                state.session.active_device = None;
                state.session.members = vec![
                    SessionMember {
                        user_id: Id::from(2),
                        username: invitation.from,
                        role: MemberRole::Owner,
                    },
                    SessionMember {
                        user_id: Id::from(1),
                        username,
                        role: invitation.role,
                    },
                ];
            });
        }
        self.0.record_jam(format!("accept:{id}"));
        Ok(())
    }

    async fn dismiss_invitation(&self, id: Id) -> Result<(), CoreError> {
        self.0.update_jam_invitations(|invitations| {
            invitations
                .received
                .retain(|invitation| invitation.id != id);
            invitations.sent.retain(|invitation| invitation.id != id);
        });
        self.0.record_jam(format!("dismiss:{id}"));
        Ok(())
    }

    async fn set_member_role(&self, user_id: Id, role: MemberRole) -> Result<(), CoreError> {
        if let Ok(guard) = self.0.connect_tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            tx.send_modify(|state| {
                if let Some(member) = state
                    .session
                    .members
                    .iter_mut()
                    .find(|member| member.user_id == user_id)
                {
                    member.role = role;
                }
            });
        }
        self.0.record_jam(format!("role:{user_id}:{role:?}"));
        Ok(())
    }

    async fn remove_member(&self, user_id: Id) -> Result<(), CoreError> {
        if let Ok(guard) = self.0.connect_tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            tx.send_modify(|state| {
                state
                    .session
                    .members
                    .retain(|member| member.user_id != user_id);
            });
        }
        self.0.record_jam(format!("remove:{user_id}"));
        Ok(())
    }

    async fn end_jam(&self) -> Result<(), CoreError> {
        self.0.update_jam_invitations(|invitations| {
            invitations.sent.clear();
        });
        if let Ok(guard) = self.0.connect_tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            tx.send_modify(|state| {
                state
                    .session
                    .members
                    .retain(|member| member.role == MemberRole::Owner);
            });
        }
        self.0.record_jam("end".to_owned());
        Ok(())
    }

    async fn leave_jam(&self) -> Result<(), CoreError> {
        if let Ok(guard) = self.0.connect_tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            let own = self.0.fixtures.session.clone();
            tx.send_modify(|state| state.session = own.clone());
        }
        self.0.record_jam("leave".to_owned());
        Ok(())
    }

    async fn artists(&self, query: &ArtistListQuery) -> Result<Page<Artist>, CoreError> {
        self.0.artist_fetches.fetch_add(1, Ordering::SeqCst);
        Ok(page(&self.0, query.offset, self.0.fixtures.artists.clone()))
    }

    async fn artist(&self, id: Id) -> Result<ArtistDetail, CoreError> {
        self.0
            .fixtures
            .artist_details
            .iter()
            .find(|d| d.artist.id == id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("artist {id}")))
    }

    async fn similar_artists(
        &self,
        artist_id: Id,
        _query: &RelatedQuery,
    ) -> Result<Related<Artist>, CoreError> {
        match FakeServer::next_related(&self.0.similar_artists, artist_id) {
            RelatedResponse::Ready(related) => Ok(related),
            RelatedResponse::NotFound => Err(CoreError::NotFound(format!("artist {artist_id}"))),
            RelatedResponse::Missing => Ok(empty_related()),
        }
    }

    async fn top_tracks(
        &self,
        artist_id: Id,
        _query: &RelatedQuery,
    ) -> Result<Related<Track>, CoreError> {
        match FakeServer::next_related(&self.0.top_tracks, artist_id) {
            RelatedResponse::Ready(related) => Ok(related),
            RelatedResponse::NotFound => Err(CoreError::NotFound(format!("artist {artist_id}"))),
            RelatedResponse::Missing => Ok(empty_related()),
        }
    }

    async fn similar_tracks(
        &self,
        track_id: Id,
        _query: &RelatedQuery,
    ) -> Result<Related<Track>, CoreError> {
        match FakeServer::next_related(&self.0.similar_tracks, track_id) {
            RelatedResponse::Ready(related) => Ok(related),
            RelatedResponse::NotFound => Err(CoreError::NotFound(format!("track {track_id}"))),
            RelatedResponse::Missing => Ok(empty_related()),
        }
    }

    async fn autoplay(
        &self,
        seed: AutoplaySeed,
        limit: Option<u32>,
    ) -> Result<AutoplayResult, CoreError> {
        if let Ok(mut guard) = self.0.autoplay_calls.lock() {
            guard.push((seed, limit));
        }
        if let Some(error) = self.0.autoplay_error() {
            return Err(error);
        }
        let tracks = self.0.autoplay_tracks();
        if !tracks.is_empty() {
            let ids: Vec<Id> = tracks.iter().map(|track| track.id).collect();
            if let Ok(guard) = self.0.connect_tx.lock()
                && let Some(tx) = guard.as_ref()
            {
                tx.send_modify(|state| {
                    state.session.seq += 1;
                    state.session.queue.extend(ids);
                });
            }
        }
        Ok(AutoplayResult { tracks })
    }

    async fn albums(&self, query: &ListQuery) -> Result<Page<Album>, CoreError> {
        self.0.album_fetches.fetch_add(1, Ordering::SeqCst);
        Ok(page(&self.0, query.offset, self.0.fixtures.albums.clone()))
    }

    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError> {
        if self.0.hold_album.load(Ordering::SeqCst) {
            self.0
                .release_album
                .acquire()
                .await
                .map_err(|_| CoreError::Shutdown)?
                .forget();
        }
        self.0
            .fixtures
            .album_details
            .iter()
            .find(|d| d.album.id == id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("album {id}")))
    }

    async fn tracks_page(&self, query: &TrackListQuery) -> Result<Page<Track>, CoreError> {
        self.0.track_page_fetches.fetch_add(1, Ordering::SeqCst);
        let mut tracks: Vec<Track> = self.0.fixtures.tracks.clone();
        for detail in &self.0.fixtures.album_details {
            tracks.extend(detail.tracks.iter().cloned());
        }
        if let Some(favorite) = query.favorite {
            tracks.retain(|track| track.favorite == favorite);
        }
        if let Some(genre) = &query.genre {
            tracks.retain(|track| {
                track
                    .genres
                    .iter()
                    .any(|track_genre| track_genre.eq_ignore_ascii_case(genre))
            });
        }
        tracks.sort_by(|left, right| left.title.cmp(&right.title));
        Ok(page(&self.0, query.offset, tracks))
    }

    async fn genres(&self) -> Result<Vec<String>, CoreError> {
        let mut genres: Vec<String> = self
            .0
            .fixtures
            .album_details
            .iter()
            .flat_map(|detail| detail.tracks.iter())
            .chain(self.0.fixtures.tracks.iter())
            .flat_map(|track| track.genres.iter().cloned())
            .collect();
        genres.sort();
        genres.dedup();
        Ok(genres)
    }

    async fn listen_rule(&self) -> Result<UserListenRule, CoreError> {
        Ok(self.0.fixtures.listen_rule.clone())
    }

    async fn favorites(&self, query: &PageQuery) -> Result<Page<Favorite>, CoreError> {
        Ok(page(
            &self.0,
            query.offset,
            self.0.fixtures.favorites.clone(),
        ))
    }

    async fn tracks(&self, ids: &[Id]) -> Result<Vec<Track>, CoreError> {
        self.0.track_batch_fetches.fetch_add(1, Ordering::SeqCst);
        if self.0.fail_track_batch.load(Ordering::SeqCst) {
            return Err(CoreError::Storage("track batch unavailable".to_owned()));
        }
        Ok(ids.iter().filter_map(|id| self.0.find_track(*id)).collect())
    }

    async fn track(&self, id: Id) -> Result<Track, CoreError> {
        self.0.track_fetches.fetch_add(1, Ordering::SeqCst);
        self.0
            .find_track(id)
            .ok_or_else(|| CoreError::NotFound(format!("track {id}")))
    }

    async fn search(&self, _query: &SearchQuery) -> Result<SearchResults, CoreError> {
        Ok(self.0.fixtures.search.clone())
    }

    async fn lyrics(&self, track_id: Id) -> Result<Option<Lyrics>, CoreError> {
        Ok(self.0.fixtures.lyrics.get(&track_id).cloned())
    }

    async fn waveform(&self, track_id: Id) -> Result<Option<Waveform>, CoreError> {
        self.0.waveform_fetches.fetch_add(1, Ordering::SeqCst);
        if self.0.hold_waveform.load(Ordering::SeqCst) {
            self.0
                .release_waveform
                .acquire()
                .await
                .map_err(|_| CoreError::Shutdown)?
                .forget();
        }
        Ok(self.0.fixtures.waveforms.get(&track_id).cloned())
    }

    async fn album_cover(
        &self,
        _album_id: Id,
        _size: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Result<Option<CoverPayload>, CoreError> {
        let bytes = self
            .0
            .fixtures
            .cover
            .clone()
            .ok_or_else(|| CoreError::NotFound("cover".to_owned()))?;
        if if_none_match == Some(FAKE_COVER_ETAG) {
            return Ok(None);
        }
        self.0.cover_fetches.fetch_add(1, Ordering::SeqCst);
        Ok(Some(CoverPayload {
            content_type: "image/png".to_owned(),
            bytes,
            etag: Some(FAKE_COVER_ETAG.to_owned()),
        }))
    }

    async fn artist_image(
        &self,
        artist_id: Id,
        _size: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Result<Option<CoverPayload>, CoreError> {
        if self.0.hold_artist_image.load(Ordering::SeqCst) {
            self.0
                .release_artist_image
                .acquire()
                .await
                .map_err(|_| CoreError::Shutdown)?
                .forget();
        }
        let image = self
            .0
            .artist_image(artist_id)
            .ok_or_else(|| CoreError::NotFound("artist image".to_owned()))?;
        if if_none_match == Some(image.etag.as_str()) {
            return Ok(None);
        }
        self.0.artist_image_fetches.fetch_add(1, Ordering::SeqCst);
        Ok(Some(CoverPayload {
            content_type: image.content_type,
            bytes: image.bytes,
            etag: Some(image.etag),
        }))
    }

    async fn set_favorite(
        &self,
        kind: FavoriteKind,
        id: Id,
        favorite: bool,
    ) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.0.favorite_writes.lock() {
            guard.push((kind, id, favorite));
        }
        Ok(())
    }

    async fn playlists(&self, query: &PageQuery) -> Result<Page<Playlist>, CoreError> {
        let items = self
            .0
            .playlists()?
            .iter()
            .map(|d| {
                let mut summary = d.playlist.clone();
                if summary.rules.is_some() {
                    summary.track_count = None;
                    summary.duration_ms = None;
                }
                summary
            })
            .collect();
        Ok(page(&self.0, query.offset, items))
    }

    async fn playlist(&self, id: Id) -> Result<PlaylistDetail, CoreError> {
        self.0
            .playlists()?
            .iter()
            .find(|d| d.playlist.id == id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))
    }

    async fn create_playlist(
        &self,
        name: &str,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        let id = self.0.next_playlist_id.fetch_add(1, Ordering::SeqCst);
        let mut detail = playlist(id, name, &[]);
        detail.entries = self.0.entries_for(tracks);
        renumber(&mut detail);
        self.0.playlists()?.push(detail.clone());
        Ok(detail)
    }

    async fn create_smart_playlist(
        &self,
        name: &str,
        rules: &SmartRules,
    ) -> Result<PlaylistDetail, CoreError> {
        let id = self.0.next_playlist_id.fetch_add(1, Ordering::SeqCst);
        let mut detail = playlist(id, name, &[]);
        detail.playlist.rules = Some(rules.clone());
        renumber(&mut detail);
        self.0.playlists()?.push(detail.clone());
        Ok(detail)
    }

    async fn set_playlist_rules(
        &self,
        id: Id,
        revision: i64,
        rules: &SmartRules,
    ) -> Result<PlaylistDetail, CoreError> {
        let smart = self
            .0
            .playlists()?
            .iter()
            .find(|d| d.playlist.id == id)
            .is_some_and(|d| d.playlist.rules.is_some());
        if !smart {
            return Err(CoreError::Validation("not a smart playlist".to_owned()));
        }
        self.0.edit_playlist(id, revision, |d| {
            d.playlist.rules = Some(rules.clone());
        })
    }

    async fn rename_playlist(
        &self,
        id: Id,
        revision: i64,
        name: &str,
    ) -> Result<PlaylistDetail, CoreError> {
        self.0
            .edit_playlist(id, revision, |d| name.clone_into(&mut d.playlist.name))
    }

    async fn import_playlist(
        &self,
        name: Option<&str>,
        content: &str,
    ) -> Result<PlaylistDetail, CoreError> {
        if let Ok(mut guard) = self.0.playlist_imports.lock() {
            guard.push((name.map(ToOwned::to_owned), content.to_owned()));
        }
        if let Some(error) = self.0.playlist_import_error() {
            return Err(error);
        }
        let id = self.0.next_playlist_id.fetch_add(1, Ordering::SeqCst);
        let name = name.unwrap_or("Imported playlist");
        let detail = playlist(id, name, &[]);
        self.0.playlists()?.push(detail.clone());
        Ok(detail)
    }

    async fn export_playlist(&self, id: Id) -> Result<String, CoreError> {
        if let Ok(mut guard) = self.0.playlist_exports.lock() {
            guard.push(id);
        }
        if let Some(error) = self.0.playlist_export_error() {
            return Err(error);
        }
        if !self
            .0
            .playlists()?
            .iter()
            .any(|detail| detail.playlist.id == id)
        {
            return Err(CoreError::NotFound("playlist".to_owned()));
        }
        Ok(self.0.playlist_export_text())
    }

    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError> {
        let mut guard = self.0.playlists()?;
        if guard
            .iter()
            .find(|d| d.playlist.id == id)
            .is_some_and(|d| d.playlist.is_read_only())
        {
            return Err(CoreError::PlaylistReadOnly);
        }
        guard.retain(|d| d.playlist.id != id);
        Ok(())
    }

    async fn add_to_playlist(
        &self,
        id: Id,
        revision: i64,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        let entries = self.0.entries_for(tracks);
        self.0
            .edit_playlist(id, revision, |d| d.entries.extend(entries))
    }

    async fn remove_from_playlist(
        &self,
        id: Id,
        revision: i64,
        position: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        self.0.edit_playlist(id, revision, |d| {
            if position < d.entries.len() {
                d.entries.remove(position);
            }
        })
    }

    async fn move_in_playlist(
        &self,
        id: Id,
        revision: i64,
        from: usize,
        to: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        self.0.edit_playlist(id, revision, |d| {
            if from < d.entries.len() {
                let entry = d.entries.remove(from);
                d.entries.insert(to.min(d.entries.len()), entry);
            }
        })
    }

    async fn history(&self, query: &PageQuery) -> Result<Page<HistoryEntry>, CoreError> {
        Ok(page(&self.0, query.offset, self.0.fixtures.history.clone()))
    }

    async fn record_history(
        &self,
        entries: &[NewHistoryEntry],
    ) -> Result<HistoryReceipt, CoreError> {
        if self.0.hold_history.load(Ordering::SeqCst) {
            self.0
                .release_history
                .acquire()
                .await
                .map_err(|_| CoreError::Shutdown)?
                .forget();
        }
        if self
            .0
            .rejected_history_tracks
            .lock()
            .is_ok_and(|tracks| entries.iter().any(|e| tracks.contains(&e.track_id)))
        {
            return Err(CoreError::Validation("bad entry".to_owned()));
        }
        if self.0.fail_history.load(Ordering::SeqCst) {
            return Err(CoreError::Disconnected("offline".to_owned()));
        }
        if let Ok(mut guard) = self.0.recorded_history.lock() {
            guard.extend_from_slice(entries);
        }
        Ok(HistoryReceipt {
            recorded: u32::try_from(entries.len()).unwrap_or(u32::MAX),
            skipped: 0,
        })
    }

    async fn stream(&self, track_id: Id, _offset_bytes: u64) -> Result<AudioSource, CoreError> {
        Ok(AudioSource {
            track_id,
            content_type: Some("audio/flac".to_owned()),
            content_length: Some(0),
            start_ms: 0,
            transcoded: false,
            gain_linear: 1.0,
            reader: Box::new(EmptyReader),
        })
    }

    async fn transcode(
        &self,
        track_id: Id,
        profile: &str,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError> {
        if let Ok(mut guard) = self.0.transcode_calls.lock() {
            guard.push((track_id, profile.to_owned(), start_ms));
        }
        if !self
            .0
            .transcode_profiles()
            .iter()
            .any(|candidate| candidate.id == profile)
        {
            return Err(CoreError::ProfileUnavailable {
                profile: profile.to_owned(),
            });
        }
        Ok(AudioSource {
            track_id,
            content_type: Some("audio/ogg; codecs=opus".to_owned()),
            content_length: None,
            start_ms,
            transcoded: true,
            gain_linear: 1.0,
            reader: Box::new(EmptyReader),
        })
    }

    async fn play_stream(
        &self,
        track_id: Id,
        options: &PlaybackOptions,
    ) -> Result<AudioSource, CoreError> {
        if let Ok(mut guard) = self.0.play_stream_calls.lock() {
            guard.push((track_id, options.clone()));
        }
        if let Some(error) = self.0.play_stream_error() {
            return Err(error);
        }
        if options
            .max_bitrate_kbps
            .is_some_and(|max| !(1..=1000).contains(&max))
        {
            return Err(CoreError::Validation(
                "max_bitrate_kbps must be 1 to 1000".to_owned(),
            ));
        }
        let track = self
            .0
            .find_track(track_id)
            .ok_or_else(|| CoreError::NotFound(format!("track {track_id}")))?;
        let source_container = match track.format.as_str() {
            "opus" | "vorbis" | "speex" => "ogg",
            "mp4" => "m4a",
            "aac" => "adts",
            other => other,
        };
        let accepted = |container: &str| -> Option<usize> {
            if options.accept.is_empty()
                || options
                    .accept
                    .iter()
                    .any(|token| normalize_accept(token) == "*")
            {
                return Some(0);
            }
            options
                .accept
                .iter()
                .position(|token| normalize_accept(token) == container)
        };
        let fits = |bitrate: Option<u32>| {
            options
                .max_bitrate_kbps
                .is_none_or(|max| bitrate.is_some_and(|bitrate| bitrate <= max))
        };
        let start_ms = options.start_ms.unwrap_or(0);
        let direct = accepted(source_container).is_some()
            && fits(
                track
                    .bitrate_kbps
                    .and_then(|bitrate| u32::try_from(bitrate).ok()),
            );
        let selected = if start_ms == 0 && direct {
            None
        } else {
            let mut choices: Vec<(u32, usize, TranscodeProfile)> = self
                .0
                .transcode_profiles()
                .into_iter()
                .filter_map(|profile| {
                    let order = accepted(&profile.container)?;
                    if options
                        .max_bitrate_kbps
                        .is_some_and(|max| profile.bitrate_kbps > max)
                    {
                        return None;
                    }
                    Some((profile.bitrate_kbps, order, profile))
                })
                .collect();
            choices.sort_by(|left, right| {
                right
                    .0
                    .cmp(&left.0)
                    .then_with(|| left.1.cmp(&right.1))
                    .then_with(|| left.2.id.cmp(&right.2.id))
            });
            choices.first().map(|(_, _, profile)| profile.id.clone())
        };
        if selected.is_none() && !(start_ms == 0 && direct) {
            return Err(CoreError::NoCompatibleFormat);
        }
        if let Ok(mut guard) = self.0.play_stream_results.lock() {
            guard.push((track_id, selected.clone(), start_ms));
        }
        Ok(AudioSource {
            track_id,
            content_type: Some("audio/ogg".to_owned()),
            content_length: None,
            start_ms,
            transcoded: selected.is_some(),
            gain_linear: 1.0,
            reader: Box::new(EmptyReader),
        })
    }
}

fn normalize_accept(token: &str) -> String {
    let lower = token.trim().to_ascii_lowercase();
    match lower.as_str() {
        "mp4" => "m4a".to_owned(),
        "oga" => "ogg".to_owned(),
        "aac" => "adts".to_owned(),
        _ => lower,
    }
}

struct EmptyReader;

impl AudioStreamReader for EmptyReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        Ok(None)
    }
}
