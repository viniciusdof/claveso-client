//! Production [`ServerGateway`] adapter backed by `claveso-sdk`.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistListQuery, CurrentUser, HistoryEntry,
    HistoryReceipt, Id, ListQuery, Lyrics, NewHistoryEntry, Page, PageQuery, Playlist,
    PlaylistDetail, SearchQuery, SearchResults, ServerInfo, SessionCommand, SignInResponse, Track,
};
use claveso_sdk::{Client, Connect, ConnectState, SdkError, TrackStream};
use tokio::sync::{RwLock, mpsc, watch};
use tracing::instrument;

use crate::CoreError;
use crate::ports::{AudioSource, AudioStreamReader, CoverPayload, GatewayConnect, ServerGateway};

const STREAM_CHANNEL_CHUNKS: usize = 16;

/// Factory constructing [`ServerGateway`] instances for a server profile.
pub trait GatewayFactory: Send + Sync {
    /// Builds a gateway targeting `base_url` with an optional Bearer `token`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidConfig`] when `base_url` is malformed.
    fn build(
        &self,
        base_url: &str,
        token: Option<&str>,
    ) -> Result<Arc<dyn ServerGateway>, CoreError>;
}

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
        Ok(Arc::new(SdkGateway::new(client)))
    }
}

/// [`ServerGateway`] implementation backed by [`claveso_sdk::Client`].
#[derive(Debug)]
pub struct SdkGateway {
    client: RwLock<Client>,
}

impl SdkGateway {
    /// Wraps an initialized [`claveso_sdk::Client`].
    #[must_use]
    pub fn new(client: Client) -> Self {
        Self {
            client: RwLock::new(client),
        }
    }

    async fn client(&self) -> Client {
        self.client.read().await.clone()
    }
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
}

impl AudioStreamReader for ChannelAudioReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        match self.rx.blocking_recv() {
            Some(Ok(chunk)) => Ok(Some(chunk)),
            Some(Err(err)) => Err(err),
            None => Ok(None),
        }
    }
}

fn spawn_stream_reader(track_id: Id, start_ms: u64, mut stream: TrackStream) -> AudioSource {
    let content_type = stream.content_type().map(str::to_owned);
    let content_length = stream.content_length();
    let (tx, rx) = mpsc::channel(STREAM_CHANNEL_CHUNKS);
    tokio::spawn(async move {
        loop {
            match stream.chunk().await {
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
        replay_gain: None,
        reader: Box::new(ChannelAudioReader { rx }),
    }
}

#[async_trait]
impl ServerGateway for SdkGateway {
    #[instrument(skip(self))]
    async fn info(&self) -> Result<ServerInfo, CoreError> {
        self.client().await.info().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self, password), fields(username, device_name))]
    async fn sign_in(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
    ) -> Result<SignInResponse, CoreError> {
        let mut client = self.client.write().await;
        client
            .sign_in(username, password, device_name)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn sign_out(&self) -> Result<(), CoreError> {
        let mut client = self.client.write().await;
        client.sign_out().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn me(&self) -> Result<CurrentUser, CoreError> {
        self.client().await.me().await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(player))]
    async fn connect(&self, player: bool) -> Result<Box<dyn GatewayConnect>, CoreError> {
        let connect = self
            .client()
            .await
            .connect(player)
            .await
            .map_err(map_sdk_error)?;
        Ok(Box::new(SdkConnect { inner: connect }))
    }

    #[instrument(skip(self))]
    async fn artists(&self, query: &ArtistListQuery) -> Result<Page<Artist>, CoreError> {
        self.client()
            .await
            .artists(query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(artist_id = %id))]
    async fn artist(&self, id: Id) -> Result<ArtistDetail, CoreError> {
        self.client().await.artist(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn albums(&self, query: &ListQuery) -> Result<Page<Album>, CoreError> {
        self.client()
            .await
            .albums(query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(album_id = %id))]
    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError> {
        self.client().await.album(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %id))]
    async fn track(&self, id: Id) -> Result<Track, CoreError> {
        self.client().await.track(id).await.map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn search(&self, query: &SearchQuery) -> Result<SearchResults, CoreError> {
        self.client()
            .await
            .search(query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %id))]
    async fn lyrics(&self, id: Id) -> Result<Option<Lyrics>, CoreError> {
        match self.client().await.lyrics(id).await {
            Ok(lyrics) => Ok(Some(lyrics)),
            Err(SdkError::NotFound(_)) => Ok(None),
            Err(err) => Err(map_sdk_error(err)),
        }
    }

    #[instrument(skip(self), fields(album_id = %album_id, ?size))]
    async fn album_cover(
        &self,
        album_id: Id,
        size: Option<u32>,
    ) -> Result<CoverPayload, CoreError> {
        let cover = self
            .client()
            .await
            .album_cover(album_id, size)
            .await
            .map_err(map_sdk_error)?;
        Ok(CoverPayload {
            content_type: cover.content_type,
            bytes: cover.bytes,
        })
    }

    #[instrument(skip(self))]
    async fn playlists(&self, query: &PageQuery) -> Result<Page<Playlist>, CoreError> {
        self.client()
            .await
            .playlists(query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id))]
    async fn playlist(&self, id: Id) -> Result<PlaylistDetail, CoreError> {
        self.client()
            .await
            .playlist(id)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self, tracks), fields(track_count = tracks.len()))]
    async fn create_playlist(
        &self,
        name: &str,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        self.client()
            .await
            .create_playlist(name, tracks)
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
        self.client()
            .await
            .rename_playlist(id, revision, name)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(playlist_id = %id))]
    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError> {
        self.client()
            .await
            .delete_playlist(id)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self, tracks), fields(playlist_id = %id, track_count = tracks.len()))]
    async fn add_to_playlist(
        &self,
        id: Id,
        revision: i64,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError> {
        self.client()
            .await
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
        self.client()
            .await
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
        self.client()
            .await
            .move_in_playlist(id, revision, from, to)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self, entries), fields(entry_count = entries.len()))]
    async fn record_history(
        &self,
        entries: &[NewHistoryEntry],
    ) -> Result<HistoryReceipt, CoreError> {
        self.client()
            .await
            .record_history(entries)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self))]
    async fn history(&self, query: &PageQuery) -> Result<Page<HistoryEntry>, CoreError> {
        self.client()
            .await
            .history(query)
            .await
            .map_err(map_sdk_error)
    }

    #[instrument(skip(self), fields(track_id = %track_id, offset))]
    async fn stream(&self, track_id: Id, offset: u64) -> Result<AudioSource, CoreError> {
        let stream = self
            .client()
            .await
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
            .client()
            .await
            .transcode(track_id, profile, start_ms)
            .await
            .map_err(map_sdk_error)?;
        Ok(spawn_stream_reader(track_id, start_ms, stream))
    }
}

/// Converts a [`claveso_sdk::SdkError`] into [`CoreError`].
#[must_use]
pub fn map_sdk_error(err: SdkError) -> CoreError {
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
        SdkError::Api { status: 409, error } => CoreError::Validation(error.message),
        SdkError::Api { status, error } => {
            CoreError::Server(format!("HTTP {status}: {}", error.message))
        }
    }
}
