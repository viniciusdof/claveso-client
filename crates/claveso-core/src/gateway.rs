//! Production [`ServerGateway`] adapter backed by `claveso-sdk`.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistListQuery, AutoplayRequest, AutoplayResult,
    AutoplaySeed, CurrentUser, Favorite, FavoriteKind, HistoryEntry, HistoryReceipt, Id,
    Invitation, Invitations, ListQuery, Lyrics, MemberRole, NewHistoryEntry, Page, PageQuery,
    Playlist, PlaylistDetail, Related, RelatedQuery, SearchQuery, SearchResults, ServerInfo,
    SessionCommand, SignInResponse, SmartRules, Track, TrackListQuery, UserListenRule, Waveform,
};
use claveso_sdk::{Client, Connect, ConnectState, PlaybackOptions, SdkError, TrackStream};
use tokio::sync::{mpsc, watch};
use tracing::{debug, instrument};

use crate::CoreError;
use crate::ports::{
    AudioSource, AudioStreamReader, CoverPayload, GatewayConnect, GatewayFactory, ServerGateway,
    StreamCancelHook,
};

const STREAM_CHANNEL_CHUNKS: usize = 16;

/// Default [`GatewayFactory`] backed by [`claveso_sdk::Client`].
#[derive(Debug, Default)]
pub struct SdkGatewayFactory;

impl GatewayFactory for SdkGatewayFactory {
    fn build(
        &self,
        base_url: &str,
        token: Option<&str>,
    ) -> Result<Arc<dyn ServerGateway>, CoreError> {
        let mut builder = Client::builder(base_url);
        if let Some(token) = token {
            builder = builder.with_token(token);
        }
        let client = builder.build().map_err(map_sdk_error)?;
        Ok(Arc::new(SdkGateway { client }))
    }
}

#[derive(Debug)]
struct SdkGateway {
    client: Client,
}

struct SdkConnect {
    inner: Connect,
}

#[async_trait]
impl GatewayConnect for SdkConnect {
    fn state(&self) -> ConnectState {
        self.inner.state()
    }

    fn subscribe(&self) -> watch::Receiver<ConnectState> {
        self.inner.subscribe()
    }

    async fn send(&self, command: SessionCommand) -> Result<(), CoreError> {
        self.inner.send(command).await.map_err(map_sdk_error)
    }
}

struct ChannelAudioReader {
    rx: mpsc::Receiver<Result<Bytes, CoreError>>,
    cancel: watch::Sender<bool>,
}

impl AudioStreamReader for ChannelAudioReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        match self.rx.blocking_recv() {
            Some(Ok(chunk)) => Ok(Some(chunk)),
            Some(Err(err)) => Err(err),
            None => Ok(None),
        }
    }

    fn cancel_hook(&self) -> Option<StreamCancelHook> {
        let cancel = self.cancel.clone();
        Some(Arc::new(move || {
            cancel.send(true).ok();
        }))
    }
}

fn spawn_stream_reader(track_id: Id, start_ms: u64, mut stream: TrackStream) -> AudioSource {
    let content_type = stream.content_type().map(str::to_owned);
    let content_length = stream.content_length();
    let (tx, rx) = mpsc::channel(STREAM_CHANNEL_CHUNKS);
    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    tokio::spawn(async move {
        loop {
            let chunk = tokio::select! {
                biased;
                _ = cancel_rx.changed() => break,
                chunk = stream.chunk() => chunk,
            };
            match chunk {
                Ok(Some(chunk)) => {
                    if tx.send(Ok(chunk)).await.is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    let _ = tx.send(Err(map_sdk_error(err))).await;
                    break;
                }
            }
        }
    });
    AudioSource {
        track_id,
        content_type,
        content_length,
        start_ms,
        transcoded: false,
        gain_linear: 1.0,
        reader: Box::new(ChannelAudioReader {
            rx,
            cancel: cancel_tx,
        }),
    }
}

#[async_trait]
impl ServerGateway for SdkGateway {
    #[instrument(skip(self))]
    async fn info(&self) -> Result<ServerInfo, CoreError> {
        self.client.info().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self, password), fields(username, device_name))]
    async fn sign_in(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
    ) -> Result<SignInResponse, CoreError> {
        self.client
            .clone()
            .sign_in(username, password, device_name)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn sign_out(&self) -> Result<(), CoreError> {
        self.client.clone().sign_out().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn me(&self) -> Result<CurrentUser, CoreError> {
        self.client.me().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(player))]
    async fn connect(&self, player: bool) -> Result<Box<dyn GatewayConnect>, CoreError> {
        let connect = self.client.connect(player).await.map_err(map_sdk_error)?;
        Ok(Box::new(SdkConnect { inner: connect }))
    }

    #[instrument(skip(self), fields(username, ?role))]
    async fn invite(&self, username: &str, role: MemberRole) -> Result<Invitation, CoreError> {
        self.client
            .invite(username, role)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn invitations(&self) -> Result<Invitations, CoreError> {
        self.client.invitations().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(invitation_id = %id))]
    async fn accept_invitation(&self, id: Id) -> Result<(), CoreError> {
        self.client
            .accept_invitation(id)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(invitation_id = %id))]
    async fn dismiss_invitation(&self, id: Id) -> Result<(), CoreError> {
        self.client
            .dismiss_invitation(id)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(user_id = %user_id, ?role))]
    async fn set_member_role(&self, user_id: Id, role: MemberRole) -> Result<(), CoreError> {
        self.client
            .set_member_role(user_id, role)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(user_id = %user_id))]
    async fn remove_member(&self, user_id: Id) -> Result<(), CoreError> {
        self.client
            .remove_member(user_id)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn end_jam(&self) -> Result<(), CoreError> {
        self.client.end_jam().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn leave_jam(&self) -> Result<(), CoreError> {
        self.client.leave_jam().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn artists(&self, query: &ArtistListQuery) -> Result<Page<Artist>, CoreError> {
        self.client.artists(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(artist_id = %id))]
    async fn artist(&self, id: Id) -> Result<ArtistDetail, CoreError> {
        self.client.artist(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(artist_id = %artist_id))]
    async fn similar_artists(
        &self,
        artist_id: Id,
        query: &RelatedQuery,
    ) -> Result<Related<Artist>, CoreError> {
        self.client
            .similar_artists(artist_id, query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(artist_id = %artist_id))]
    async fn top_tracks(
        &self,
        artist_id: Id,
        query: &RelatedQuery,
    ) -> Result<Related<Track>, CoreError> {
        self.client
            .top_tracks(artist_id, query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %track_id))]
    async fn similar_tracks(
        &self,
        track_id: Id,
        query: &RelatedQuery,
    ) -> Result<Related<Track>, CoreError> {
        self.client
            .similar_tracks(track_id, query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(seed_kind = seed.kind(), ?limit))]
    async fn autoplay(
        &self,
        seed: AutoplaySeed,
        limit: Option<u32>,
    ) -> Result<AutoplayResult, CoreError> {
        let request = AutoplayRequest { seed, limit };
        self.client
            .autoplay(&request)
            .await
            .map_err(map_autoplay_error)
    }

    #[instrument(skip(self))]
    async fn albums(&self, query: &ListQuery) -> Result<Page<Album>, CoreError> {
        self.client.albums(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(album_id = %id))]
    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError> {
        self.client.album(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(offset = query.offset, limit = query.limit))]
    async fn tracks_page(&self, query: &TrackListQuery) -> Result<Page<Track>, CoreError> {
        self.client.list_tracks(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn genres(&self) -> Result<Vec<String>, CoreError> {
        self.client.genres().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn listen_rule(&self) -> Result<UserListenRule, CoreError> {
        self.client.listen_rule().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(offset = query.offset))]
    async fn favorites(&self, query: &PageQuery) -> Result<Page<Favorite>, CoreError> {
        self.client.favorites(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_count = ids.len()))]
    async fn tracks(&self, ids: &[Id]) -> Result<Vec<Track>, CoreError> {
        self.client.tracks(ids).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %id))]
    async fn track(&self, id: Id) -> Result<Track, CoreError> {
        self.client.track(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn search(&self, query: &SearchQuery) -> Result<SearchResults, CoreError> {
        self.client.search(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %id))]
    async fn lyrics(&self, id: Id) -> Result<Option<Lyrics>, CoreError> {
        match self.client.lyrics(id).await {
            Ok(lyrics) => Ok(Some(lyrics)),
            Err(SdkError::NotFound(_)) => Ok(None),
            Err(err) => Err(map_sdk_error(err)),
        }
    }

    #[instrument(skip(self), fields(track_id = %id))]
    async fn waveform(&self, id: Id) -> Result<Option<Waveform>, CoreError> {
        match self.client.waveform(id).await {
            Ok(waveform) => Ok(Some(waveform)),
            Err(SdkError::NotFound(_)) => Ok(None),
            Err(err) => Err(map_sdk_error(err)),
        }
    }

    #[instrument(skip(self), fields(album_id = %album_id, ?size, ?if_none_match))]
    async fn album_cover(
        &self,
        album_id: Id,
        size: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Result<Option<CoverPayload>, CoreError> {
        let cover = self
            .client
            .album_cover(album_id, size, if_none_match)
            .await
            .map_err(map_sdk_error)?;
        Ok(cover.map(|cover| CoverPayload {
            content_type: cover.content_type,
            bytes: cover.bytes,
            etag: cover.etag,
        }))
    }

    #[instrument(skip(self), fields(artist_id = %artist_id, ?size, ?if_none_match))]
    async fn artist_image(
        &self,
        artist_id: Id,
        size: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Result<Option<CoverPayload>, CoreError> {
        let image = self
            .client
            .artist_image(artist_id, size, if_none_match)
            .await
            .map_err(map_sdk_error)?;
        Ok(image.map(|image| CoverPayload {
            content_type: image.content_type,
            bytes: image.bytes,
            etag: image.etag,
        }))
    }

    #[instrument(skip(self))]
    async fn set_favorite(
        &self,
        kind: FavoriteKind,
        id: Id,
        favorite: bool,
    ) -> Result<(), CoreError> {
        let result = if favorite {
            self.client.set_favorite(kind, id).await
        } else {
            self.client.remove_favorite(kind, id).await
        };
        result.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn playlists(&self, query: &PageQuery) -> Result<Page<Playlist>, CoreError> {
        self.client.playlists(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id))]
    async fn playlist(&self, id: Id) -> Result<PlaylistDetail, CoreError> {
        self.client.playlist(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self, tracks), fields(track_count = tracks.len()))]
    async fn create_playlist(
        &self,
        name: &str,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .create_playlist(name, tracks)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self, rules), fields(smart = true))]
    async fn create_smart_playlist(
        &self,
        name: &str,
        rules: &SmartRules,
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .create_smart_playlist(name, rules)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self, rules), fields(playlist_id = %id, revision))]
    async fn set_playlist_rules(
        &self,
        id: Id,
        revision: i64,
        rules: &SmartRules,
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .set_playlist_rules(id, revision, rules)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id))]
    async fn rename_playlist(
        &self,
        id: Id,
        revision: i64,
        name: &str,
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .rename_playlist(id, revision, name)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id))]
    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError> {
        self.client.delete_playlist(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self, content), fields(has_name = name.is_some()))]
    async fn import_playlist(
        &self,
        name: Option<&str>,
        content: &str,
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .import_playlist(name, content)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id))]
    async fn export_playlist(&self, id: Id) -> Result<String, CoreError> {
        self.client.export_playlist(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self, tracks), fields(playlist_id = %id, track_count = tracks.len()))]
    async fn add_to_playlist(
        &self,
        id: Id,
        revision: i64,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .add_to_playlist(id, revision, tracks)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id, revision, position))]
    async fn remove_from_playlist(
        &self,
        id: Id,
        revision: i64,
        position: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .remove_from_playlist(id, revision, position)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id, revision, from, to))]
    async fn move_in_playlist(
        &self,
        id: Id,
        revision: i64,
        from: usize,
        to: usize,
    ) -> Result<PlaylistDetail, CoreError> {
        self.client
            .move_in_playlist(id, revision, from, to)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self, entries), fields(entry_count = entries.len()))]
    async fn record_history(
        &self,
        entries: &[NewHistoryEntry],
    ) -> Result<HistoryReceipt, CoreError> {
        self.client
            .record_history(entries)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn history(&self, query: &PageQuery) -> Result<Page<HistoryEntry>, CoreError> {
        self.client.history(query).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %track_id, offset))]
    async fn stream(&self, track_id: Id, offset: u64) -> Result<AudioSource, CoreError> {
        let stream = self
            .client
            .stream(track_id, offset)
            .await
            .map_err(map_sdk_error)?;
        Ok(spawn_stream_reader(track_id, 0, stream))
    }

    #[instrument(skip(self), fields(track_id = %track_id, profile, start_ms))]
    async fn transcode(
        &self,
        track_id: Id,
        profile: &str,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError> {
        let stream = self
            .client
            .transcode(track_id, profile, start_ms)
            .await
            .map_err(|err| map_transcode_error(err, profile))?;
        let mut source = spawn_stream_reader(track_id, start_ms, stream);
        source.transcoded = true;
        Ok(source)
    }

    #[instrument(skip(self, options), fields(track_id = %track_id, max_bitrate = ?options.max_bitrate_kbps, start_ms = ?options.start_ms))]
    async fn play_stream(
        &self,
        track_id: Id,
        options: &PlaybackOptions,
    ) -> Result<AudioSource, CoreError> {
        let stream = self
            .client
            .play_stream(track_id, options)
            .await
            .map_err(map_sdk_error)?;
        let mode = stream.playback_mode().map(str::to_owned);
        let profile = stream.profile().map(str::to_owned);
        debug!(?mode, ?profile, "opened negotiated stream");
        let transcoded = mode.as_deref() == Some("transcode");
        let start_ms = options.start_ms.unwrap_or(0);
        let mut source = spawn_stream_reader(track_id, start_ms, stream);
        source.transcoded = transcoded;
        Ok(source)
    }
}

fn map_transcode_error(err: SdkError, profile: &str) -> CoreError {
    match err {
        SdkError::Api { status: 400, error } if error.code == "invalid_profile" => {
            CoreError::ProfileUnavailable {
                profile: profile.to_owned(),
            }
        }
        other => map_sdk_error(other),
    }
}

fn map_autoplay_error(err: SdkError) -> CoreError {
    match err {
        SdkError::Api { status: 409, error } if error.code == "not_connected" => {
            CoreError::NotConnected
        }
        SdkError::Api { status: 409, error } if error.code == "queue_too_long" => {
            CoreError::QueueFull
        }
        SdkError::Api { status: 403, .. } => CoreError::QueueForbidden,
        other => map_sdk_error(other),
    }
}

pub(crate) fn map_sdk_error(err: SdkError) -> CoreError {
    match err {
        SdkError::InvalidBaseUrl(msg) => CoreError::InvalidConfig(msg),
        SdkError::Unauthorized(_) => CoreError::AuthRequired,
        SdkError::NotFound(api) => CoreError::NotFound(api.message),
        SdkError::Validation(api) => CoreError::Validation(api.message),
        SdkError::Rejected { code, message } => CoreError::Validation(format!("{code}: {message}")),
        SdkError::RateLimited { retry_after, .. } => CoreError::RateLimited { retry_after },
        SdkError::Disconnected | SdkError::Transport(_) | SdkError::WebSocket(_) => {
            CoreError::Disconnected(err.to_string())
        }
        SdkError::Api { status: 409, .. } => CoreError::Conflict,
        SdkError::Api { status: 403, error } if error.code == "read_only" => {
            CoreError::PlaylistReadOnly
        }
        SdkError::Api { status: 406, .. } => CoreError::NoCompatibleFormat,
        SdkError::Api { status, error } => {
            CoreError::Server(format!("HTTP {status}: {}", error.message))
        }
    }
}

#[cfg(test)]
mod tests {
    use claveso_sdk::protocol::ApiError;

    use super::*;

    fn api_error(status: u16, code: &str) -> SdkError {
        SdkError::Api {
            status,
            error: ApiError {
                code: code.to_owned(),
                message: "detail".to_owned(),
                details: Vec::new(),
            },
        }
    }

    #[test]
    fn read_only_playlist_error_maps_to_localized_kind() {
        assert_eq!(
            map_sdk_error(api_error(403, "read_only")),
            CoreError::PlaylistReadOnly
        );
        assert!(matches!(
            map_sdk_error(api_error(403, "forbidden")),
            CoreError::Server(_)
        ));
    }

    #[test]
    fn autoplay_errors_map_to_localized_kinds() {
        assert_eq!(
            map_autoplay_error(api_error(409, "not_connected")),
            CoreError::NotConnected
        );
        assert_eq!(
            map_autoplay_error(api_error(409, "queue_too_long")),
            CoreError::QueueFull
        );
        assert_eq!(
            map_autoplay_error(api_error(403, "forbidden")),
            CoreError::QueueForbidden
        );
        assert_eq!(
            map_autoplay_error(SdkError::Validation(ApiError {
                code: "validation_error".to_owned(),
                message: "Must be 1 to 50".to_owned(),
                details: Vec::new(),
            })),
            CoreError::Validation("Must be 1 to 50".to_owned())
        );
        assert!(matches!(
            map_autoplay_error(SdkError::NotFound(ApiError {
                code: "not_found".to_owned(),
                message: "Track not found".to_owned(),
                details: Vec::new(),
            })),
            CoreError::NotFound(_)
        ));
    }

    #[test]
    fn rate_limited_error_keeps_retry_after() {
        let error = SdkError::RateLimited {
            error: ApiError {
                code: "rate_limited".to_owned(),
                message: "too many invitations".to_owned(),
                details: Vec::new(),
            },
            retry_after: Some(std::time::Duration::from_secs(30)),
        };
        assert_eq!(
            map_sdk_error(error),
            CoreError::RateLimited {
                retry_after: Some(std::time::Duration::from_secs(30)),
            }
        );
    }

    #[test]
    fn stream_errors_map_to_distinct_kinds() {
        assert_eq!(
            map_transcode_error(api_error(400, "invalid_profile"), "opus-128"),
            CoreError::ProfileUnavailable {
                profile: "opus-128".to_owned(),
            }
        );
        assert_eq!(
            map_sdk_error(api_error(406, "no_compatible_format")),
            CoreError::NoCompatibleFormat
        );
        assert!(matches!(
            map_sdk_error(api_error(503, "transcode_unavailable")),
            CoreError::Server(_)
        ));
    }
}
