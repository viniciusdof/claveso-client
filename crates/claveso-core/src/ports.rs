//! Swappable platform port traits and default no-op / in-memory adapters.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use claveso_sdk::ConnectState;
use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistListQuery, CurrentUser, HistoryEntry,
    HistoryReceipt, Id, ListQuery, Lyrics, NewHistoryEntry, Page, PageQuery, Playlist,
    PlaylistDetail, SearchQuery, SearchResults, ServerInfo, SessionCommand, SignInResponse, Track,
};
use tokio::sync::watch;

use crate::CoreError;
use crate::config::{ClientFlavor, ProfileId};
use crate::gateway::{GatewayFactory, SdkGatewayFactory};

/// Callback invoked whenever `claveso-core` publishes a new snapshot or event.
pub type WakeupCallback = Arc<dyn Fn() + Send + Sync>;

/// Callback delivering events from an [`AudioBackend`] back into `claveso-core`.
pub type AudioEventSink = Arc<dyn Fn(AudioEvent) + Send + Sync>;

/// Callback delivering OS media commands from [`MediaControls`] into `claveso-core`.
pub type MediaCommandSink = Arc<dyn Fn(MediaCommand) + Send + Sync>;

/// Byte-chunk reader decoupling [`AudioBackend`] implementations from `claveso-sdk`.
pub trait AudioStreamReader: Send {
    /// Pulls the next chunk of audio bytes; returns `Ok(None)` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] or [`CoreError::Disconnected`] if reading fails.
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError>;
}

/// Stream descriptor and metadata passed to [`AudioBackend::load`] or [`AudioBackend::prefetch`].
pub struct AudioSource {
    /// Track identifier being streamed.
    pub track_id: Id,
    /// MIME content type, such as `audio/flac` or `audio/ogg; codecs=opus`.
    pub content_type: Option<String>,
    /// Total remaining byte length when known.
    pub content_length: Option<u64>,
    /// Starting timestamp offset in milliseconds (non-zero for live transcode seeks).
    pub start_ms: u64,
    /// Peak-limited `ReplayGain` multiplier applied to this track only.
    pub gain_linear: f32,
    /// Progressive byte-chunk reader.
    pub reader: Box<dyn AudioStreamReader>,
}

impl std::fmt::Debug for AudioSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioSource")
            .field("track_id", &self.track_id)
            .field("content_type", &self.content_type)
            .field("content_length", &self.content_length)
            .field("start_ms", &self.start_ms)
            .field("gain_linear", &self.gain_linear)
            .finish_non_exhaustive()
    }
}

/// Playback lifecycle event emitted by an [`AudioBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioEvent {
    /// Current decoded playback position in milliseconds.
    Position {
        /// Track identifier.
        track_id: Id,
        /// Elapsed playback time in milliseconds.
        position_ms: u64,
    },
    /// Buffering state transition.
    Buffering {
        /// Track identifier.
        track_id: Id,
        /// Whether the output is waiting for stream data.
        buffering: bool,
    },
    /// Track finished decoding and draining to output.
    TrackEnded {
        /// Track identifier that ended.
        track_id: Id,
    },
    /// The playing track can no longer be sought locally and must be loaded again at `position_ms`.
    ReloadRequired {
        /// Track identifier to reload.
        track_id: Id,
        /// Target playback position in milliseconds.
        position_ms: u64,
    },
    /// Unrecoverable audio pipeline error.
    Error {
        /// Track identifier affected.
        track_id: Id,
        /// Human-readable reason.
        message: String,
    },
}

/// Swappable audio rendering backend controlled by `claveso-core`.
pub trait AudioBackend: Send + Sync {
    /// Registers the sink receiving playback events.
    fn set_event_sink(&self, sink: AudioEventSink);

    /// Loads and begins playing `source`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] if the backend cannot start playback.
    fn load(&self, source: AudioSource) -> Result<(), CoreError>;

    /// Takes over the prefetched `track_id` once it plays gaplessly; `false` means load it instead.
    fn adopt(&self, track_id: Id) -> bool;

    /// Prefetches the next track for gapless transition.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] if prefetching fails.
    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError>;

    /// Pauses output without dropping the active stream.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn pause(&self) -> Result<(), CoreError>;

    /// Resumes paused output.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn resume(&self) -> Result<(), CoreError>;

    /// Seeks `track_id` when it is the track being heard; other ids are ignored.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] if local seeking fails.
    fn seek(&self, track_id: Id, position_ms: u64) -> Result<(), CoreError>;

    /// Sets user volume as a percentage from 0 to 100.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn set_volume(&self, volume: u8) -> Result<(), CoreError>;

    /// Replaces the peak-limited `ReplayGain` multiplier of `track_id` if it is playing or prefetched.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError>;

    /// Stops output and drops any active or prefetched streams.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn stop(&self) -> Result<(), CoreError>;
}

/// No-op [`AudioBackend`] for `--remote` mode and headless tests.
#[derive(Debug, Default)]
pub struct NoopAudioBackend;

impl AudioBackend for NoopAudioBackend {
    fn set_event_sink(&self, _sink: AudioEventSink) {}

    fn load(&self, _source: AudioSource) -> Result<(), CoreError> {
        Ok(())
    }

    fn adopt(&self, _track_id: Id) -> bool {
        false
    }

    fn prefetch(&self, _source: AudioSource) -> Result<(), CoreError> {
        Ok(())
    }

    fn pause(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn resume(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn seek(&self, _track_id: Id, _position_ms: u64) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_volume(&self, _volume: u8) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_gain_linear(&self, _track_id: Id, _gain: f32) -> Result<(), CoreError> {
        Ok(())
    }

    fn stop(&self) -> Result<(), CoreError> {
        Ok(())
    }
}

/// Per-client credential key isolating tokens across client flavors on one machine.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretKey {
    /// Server profile identifier.
    pub profile_id: ProfileId,
    /// Client flavor identifier.
    pub client_flavor: ClientFlavor,
}

impl SecretKey {
    /// Creates a secret key for `(profile_id, client_flavor)`.
    #[must_use]
    pub const fn new(profile_id: ProfileId, client_flavor: ClientFlavor) -> Self {
        Self {
            profile_id,
            client_flavor,
        }
    }

    /// Formats a stable storage key string.
    #[must_use]
    pub fn as_storage_id(&self) -> String {
        format!(
            "{}:{}",
            self.profile_id.as_str(),
            self.client_flavor.as_key()
        )
    }
}

/// Platform credential store for per-device Bearer tokens.
pub trait SecretStore: Send + Sync {
    /// Loads a stored Bearer token, returning `Ok(None)` when absent.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SecretStore`] on storage failure.
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError>;

    /// Saves or overwrites a Bearer token.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SecretStore`] on storage failure.
    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError>;

    /// Deletes a stored Bearer token if present.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SecretStore`] on storage failure.
    fn delete(&self, key: &SecretKey) -> Result<(), CoreError>;
}

/// Ephemeral in-memory [`SecretStore`] for tests and non-persistent sessions.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    entries: Mutex<HashMap<SecretKey, String>>,
}

impl InMemorySecretStore {
    fn lock_entries(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<SecretKey, String>>, CoreError> {
        self.entries
            .lock()
            .map_err(|_| CoreError::SecretStore("secret store lock poisoned".to_owned()))
    }
}

impl SecretStore for InMemorySecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError> {
        Ok(self.lock_entries()?.get(key).cloned())
    }

    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError> {
        self.lock_entries()?.insert(key.clone(), token.to_owned());
        Ok(())
    }

    fn delete(&self, key: &SecretKey) -> Result<(), CoreError> {
        self.lock_entries()?.remove(key);
        Ok(())
    }
}

/// Command received from OS media keys or lock-screen controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    /// Resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Toggle play/pause.
    Toggle,
    /// Skip to next track.
    Next,
    /// Go to previous track.
    Previous,
    /// Stop playback.
    Stop,
    /// Seek to absolute position in milliseconds.
    Seek {
        /// Target position in milliseconds.
        position_ms: u64,
    },
}

/// Now-playing metadata published to OS media controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaMetadata {
    /// Track title.
    pub title: String,
    /// Formatted artist string.
    pub artist: String,
    /// Optional album title.
    pub album: Option<String>,
    /// Track duration in milliseconds.
    pub duration_ms: Option<u64>,
    /// Local path to cached album artwork.
    pub cover_path: Option<PathBuf>,
}

/// Playback state published to OS media controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPlaybackState {
    /// Nothing playing.
    Stopped,
    /// Playing at `position_ms`.
    Playing {
        /// Current position in milliseconds.
        position_ms: u64,
    },
    /// Paused at `position_ms`.
    Paused {
        /// Current position in milliseconds.
        position_ms: u64,
    },
}

/// OS media-controls bridge (MPRIS, macOS Now Playing, Windows SMTC, `MediaSession`).
pub trait MediaControls: Send + Sync {
    /// Registers the sink receiving commands from the OS.
    fn set_command_sink(&self, sink: MediaCommandSink);

    /// Updates now-playing metadata displayed by the OS.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::MediaControls`] if the OS bridge fails.
    fn set_metadata(&self, metadata: Option<&MediaMetadata>) -> Result<(), CoreError>;

    /// Updates playback state and progress displayed by the OS.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::MediaControls`] if the OS bridge fails.
    fn set_playback(&self, state: MediaPlaybackState) -> Result<(), CoreError>;
}

/// No-op [`MediaControls`] for headless tests or platforms without OS media integration.
#[derive(Debug, Default)]
pub struct NoopMediaControls;

impl MediaControls for NoopMediaControls {
    fn set_command_sink(&self, _sink: MediaCommandSink) {}

    fn set_metadata(&self, _metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_playback(&self, _state: MediaPlaybackState) -> Result<(), CoreError> {
        Ok(())
    }
}

/// Album cover image payload returned by [`ServerGateway::album_cover`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverPayload {
    /// MIME content type.
    pub content_type: String,
    /// Encoded image bytes.
    pub bytes: Bytes,
}

/// Async Connect session handle abstracted behind [`ServerGateway`].
#[async_trait]
pub trait GatewayConnect: Send + Sync {
    /// Returns a copy of the latest [`ConnectState`].
    fn state(&self) -> ConnectState;

    /// Returns a watch receiver notified on every Connect update.
    fn subscribe(&self) -> watch::Receiver<ConnectState>;

    /// Sends a [`SessionCommand`] and waits until reflected in session state.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if disconnected or rejected by the server.
    async fn send(&self, command: SessionCommand) -> Result<(), CoreError>;
}

/// Async transport port over `claveso-sdk` allowing offline fake implementations in tests.
#[async_trait]
pub trait ServerGateway: Send + Sync {
    /// Fetches server capabilities and version metadata.
    async fn info(&self) -> Result<ServerInfo, CoreError>;

    /// Authenticates as a new device and returns the issued token.
    async fn sign_in(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
    ) -> Result<SignInResponse, CoreError>;

    /// Revokes the active device token.
    async fn sign_out(&self) -> Result<(), CoreError>;

    /// Fetches the signed-in user.
    async fn me(&self) -> Result<CurrentUser, CoreError>;

    /// Joins the live Connect WebSocket session.
    async fn connect(&self, player: bool) -> Result<Box<dyn GatewayConnect>, CoreError>;

    /// Fetches a page of artists.
    async fn artists(&self, query: &ArtistListQuery) -> Result<Page<Artist>, CoreError>;

    /// Fetches an artist and their albums.
    async fn artist(&self, id: Id) -> Result<ArtistDetail, CoreError>;

    /// Fetches a page of albums.
    async fn albums(&self, query: &ListQuery) -> Result<Page<Album>, CoreError>;

    /// Fetches an album and its tracks.
    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError>;

    /// Fetches a single track.
    async fn track(&self, id: Id) -> Result<Track, CoreError>;

    /// Searches artists, albums, and tracks.
    async fn search(&self, query: &SearchQuery) -> Result<SearchResults, CoreError>;

    /// Fetches lyrics for a track.
    async fn lyrics(&self, id: Id) -> Result<Option<Lyrics>, CoreError>;

    /// Fetches an album cover image.
    async fn album_cover(&self, album_id: Id, size: Option<u32>)
    -> Result<CoverPayload, CoreError>;

    /// Fetches a page of user playlists.
    async fn playlists(&self, query: &PageQuery) -> Result<Page<Playlist>, CoreError>;

    /// Fetches a playlist and its entries.
    async fn playlist(&self, id: Id) -> Result<PlaylistDetail, CoreError>;

    /// Creates a new playlist.
    async fn create_playlist(&self, name: &str, tracks: &[Id])
    -> Result<PlaylistDetail, CoreError>;

    /// Renames a playlist still at `revision`.
    async fn rename_playlist(
        &self,
        id: Id,
        revision: i64,
        name: &str,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Deletes a playlist.
    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError>;

    /// Appends tracks to a playlist still at `revision`.
    async fn add_to_playlist(
        &self,
        id: Id,
        revision: i64,
        tracks: &[Id],
    ) -> Result<PlaylistDetail, CoreError>;

    /// Removes a track from a playlist if still at `revision`.
    async fn remove_from_playlist(
        &self,
        id: Id,
        revision: i64,
        position: usize,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Moves a track within a playlist if still at `revision`.
    async fn move_in_playlist(
        &self,
        id: Id,
        revision: i64,
        from: usize,
        to: usize,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Records a batch of idempotent listening history entries.
    async fn record_history(
        &self,
        entries: &[NewHistoryEntry],
    ) -> Result<HistoryReceipt, CoreError>;

    /// Fetches a page of listening history.
    async fn history(&self, query: &PageQuery) -> Result<Page<HistoryEntry>, CoreError>;

    /// Opens an original audio stream starting at `offset` bytes.
    async fn stream(&self, track_id: Id, offset: u64) -> Result<AudioSource, CoreError>;

    /// Opens a live transcoded audio stream starting at `start_ms`.
    async fn transcode(
        &self,
        track_id: Id,
        profile: &str,
        start_ms: u64,
    ) -> Result<AudioSource, CoreError>;
}

/// Platform adapters injected into [`crate::Core::start`].
pub struct PlatformAdapters {
    /// Audio playback implementation.
    pub audio: Arc<dyn AudioBackend>,
    /// Per-client credential store.
    pub secrets: Arc<dyn SecretStore>,
    /// OS media controls bridge.
    pub media_controls: Arc<dyn MediaControls>,
    /// Factory creating [`ServerGateway`] connections per server profile.
    pub gateway_factory: Arc<dyn GatewayFactory>,
    /// Optional UI wakeup hook invoked on state/event updates.
    pub on_wake: Option<WakeupCallback>,
}

impl PlatformAdapters {
    /// Starts building [`PlatformAdapters`] with no-op / in-memory defaults.
    #[must_use]
    pub fn builder() -> PlatformAdaptersBuilder {
        PlatformAdaptersBuilder::default()
    }
}

impl Default for PlatformAdapters {
    fn default() -> Self {
        Self::builder().build()
    }
}

impl std::fmt::Debug for PlatformAdapters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformAdapters")
            .field("has_on_wake", &self.on_wake.is_some())
            .finish_non_exhaustive()
    }
}

/// Builder for [`PlatformAdapters`].
pub struct PlatformAdaptersBuilder {
    audio: Arc<dyn AudioBackend>,
    secrets: Arc<dyn SecretStore>,
    media_controls: Arc<dyn MediaControls>,
    gateway_factory: Arc<dyn GatewayFactory>,
    on_wake: Option<WakeupCallback>,
}

impl Default for PlatformAdaptersBuilder {
    fn default() -> Self {
        Self {
            audio: Arc::new(NoopAudioBackend),
            secrets: Arc::new(InMemorySecretStore::default()),
            media_controls: Arc::new(NoopMediaControls),
            gateway_factory: Arc::new(SdkGatewayFactory),
            on_wake: None,
        }
    }
}

impl PlatformAdaptersBuilder {
    /// Sets the [`AudioBackend`] implementation.
    #[must_use]
    pub fn audio(mut self, audio: Arc<dyn AudioBackend>) -> Self {
        self.audio = audio;
        self
    }

    /// Sets the [`SecretStore`] implementation.
    #[must_use]
    pub fn secrets(mut self, secrets: Arc<dyn SecretStore>) -> Self {
        self.secrets = secrets;
        self
    }

    /// Sets the [`MediaControls`] implementation.
    #[must_use]
    pub fn media_controls(mut self, media_controls: Arc<dyn MediaControls>) -> Self {
        self.media_controls = media_controls;
        self
    }

    /// Sets the [`GatewayFactory`] used to build server gateways (e.g. fakes in tests).
    #[must_use]
    pub fn gateway_factory(mut self, gateway_factory: Arc<dyn GatewayFactory>) -> Self {
        self.gateway_factory = gateway_factory;
        self
    }

    /// Sets an optional UI wakeup callback invoked after snapshot or event updates.
    #[must_use]
    pub fn on_wake(mut self, callback: WakeupCallback) -> Self {
        self.on_wake = Some(callback);
        self
    }

    /// Builds [`PlatformAdapters`].
    #[must_use]
    pub fn build(self) -> PlatformAdapters {
        PlatformAdapters {
            audio: self.audio,
            secrets: self.secrets,
            media_controls: self.media_controls,
            gateway_factory: self.gateway_factory,
            on_wake: self.on_wake,
        }
    }
}
