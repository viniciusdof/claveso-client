//! Commands dispatched from frontends into `claveso-core`.

use std::fmt;

use claveso_sdk::protocol::{ArtistListQuery, Id, ListQuery, PageQuery, Repeat, SearchQuery};

use crate::config::{AudioQuality, ProfileId, ReplayGainMode};

/// Monotonic identifier correlating a dispatched [`Command`] with its [`crate::Event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub u64);

/// Password wrapper whose [`fmt::Debug`] output is always redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    /// Wraps a plaintext secret string.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Exposes the underlying secret value at the network/storage boundary.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Frontend intent dispatched synchronously to [`crate::CoreHandle::dispatch`].
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Selects an existing configured profile and restores its session.
    SelectProfile {
        /// Target profile identifier.
        profile_id: ProfileId,
    },
    /// Authenticates against a server and saves/updates the profile.
    SignIn {
        /// Local profile identifier.
        profile_id: ProfileId,
        /// User-facing profile label.
        label: String,
        /// Server base URL.
        base_url: String,
        /// Account username.
        username: String,
        /// Account password (redacted in `Debug`).
        password: SecretString,
        /// Optional override for the registered device name.
        device_name: Option<String>,
    },
    /// Revokes the active client token and signs out.
    SignOut,
    /// Removes a saved profile and deletes its stored credential.
    RemoveProfile {
        /// Profile identifier to remove.
        profile_id: ProfileId,
    },

    /// Opens or reconnects the Connect session for the active profile.
    Connect,
    /// Disconnects the Connect session without signing out.
    Disconnect,

    /// Replaces the Connect queue and starts playing at `start_index`.
    PlayQueue {
        /// Ordered track identifiers.
        tracks: Vec<Id>,
        /// Zero-based index to play first.
        start_index: usize,
    },
    /// Loads an album's tracks and starts playback at `start_index`.
    PlayAlbum {
        /// Target album identifier.
        album_id: Id,
        /// Zero-based index to play first.
        start_index: usize,
    },
    /// Loads a playlist's available tracks and starts playback at `start_index`.
    PlayPlaylist {
        /// Target playlist identifier.
        playlist_id: Id,
        /// Zero-based index to play first.
        start_index: usize,
    },
    /// Resumes playback.
    Resume,
    /// Pauses playback.
    Pause,
    /// Toggles between playing and paused.
    TogglePlayPause,
    /// Seeks within the current track.
    Seek {
        /// Target position in milliseconds.
        position_ms: u64,
    },
    /// Skips to the next queue item.
    Next,
    /// Restarts the track or goes to the previous queue item.
    Previous,
    /// Jumps to a specific queue index.
    SkipTo {
        /// Zero-based queue index.
        index: usize,
    },
    /// Appends tracks to the Connect queue.
    Enqueue {
        /// Track identifiers to append.
        tracks: Vec<Id>,
    },
    /// Removes an entry from the Connect queue.
    RemoveFromQueue {
        /// Zero-based queue index.
        index: usize,
    },
    /// Sets session volume from 0 to 100.
    SetVolume {
        /// Target volume percentage.
        volume: u8,
    },
    /// Enables or disables queue shuffle.
    SetShuffle {
        /// Whether shuffle is enabled.
        enabled: bool,
    },
    /// Sets the repeat mode.
    SetRepeat {
        /// Target repeat mode.
        repeat: Repeat,
    },
    /// Transfers playback to another Connect device.
    TransferTo {
        /// Target Connect device identifier.
        device_id: Id,
    },

    /// Updates the preferred audio quality / transcode profile.
    SetAudioQuality {
        /// Target audio quality.
        quality: AudioQuality,
    },
    /// Updates `ReplayGain` normalization mode and preamp offset.
    SetReplayGain {
        /// Normalization mode.
        mode: ReplayGainMode,
        /// Preamp offset in dB.
        preamp_db: f64,
    },

    /// Loads a page of artists.
    LoadArtists {
        /// Paging and filter query.
        query: ArtistListQuery,
    },
    /// Loads an artist and their albums.
    LoadArtist {
        /// Artist identifier.
        id: Id,
    },
    /// Loads a page of albums.
    LoadAlbums {
        /// Paging and library filter query.
        query: ListQuery,
    },
    /// Loads an album and its tracks.
    LoadAlbum {
        /// Album identifier.
        id: Id,
    },
    /// Loads a single track.
    LoadTrack {
        /// Track identifier.
        id: Id,
    },
    /// Searches artists, albums, and tracks.
    Search {
        /// Full-text search query.
        query: SearchQuery,
    },
    /// Ensures an album cover is cached on disk and emits [`crate::Event::CoverReady`].
    LoadCover {
        /// Album identifier.
        album_id: Id,
        /// Optional longest side in pixels (`256`, `512`, or original when `None`).
        size: Option<u32>,
    },
    /// Loads lyrics for a track.
    LoadLyrics {
        /// Track identifier.
        track_id: Id,
    },

    /// Loads a page of user playlists.
    LoadPlaylists {
        /// Paging query.
        query: PageQuery,
    },
    /// Loads a playlist and its entries.
    LoadPlaylist {
        /// Playlist identifier.
        id: Id,
    },
    /// Creates a new playlist.
    CreatePlaylist {
        /// Playlist name.
        name: String,
        /// Initial track identifiers.
        tracks: Vec<Id>,
    },
    /// Renames an existing playlist at `revision`.
    RenamePlaylist {
        /// Playlist identifier.
        id: Id,
        /// Expected playlist revision for optimistic concurrency.
        revision: i64,
        /// New playlist name.
        name: String,
    },
    /// Deletes a playlist.
    DeletePlaylist {
        /// Playlist identifier.
        id: Id,
    },
    /// Appends tracks to a playlist at `revision`.
    AddToPlaylist {
        /// Playlist identifier.
        id: Id,
        /// Expected playlist revision for optimistic concurrency.
        revision: i64,
        /// Track identifiers to append.
        tracks: Vec<Id>,
    },
    /// Removes a track entry from a playlist at `position`.
    RemoveFromPlaylist {
        /// Playlist identifier.
        id: Id,
        /// Expected playlist revision for optimistic concurrency.
        revision: i64,
        /// Zero-based entry index.
        position: usize,
    },
    /// Moves a playlist entry from `from` to `to`.
    MoveInPlaylist {
        /// Playlist identifier.
        id: Id,
        /// Expected playlist revision for optimistic concurrency.
        revision: i64,
        /// Original zero-based entry index.
        from: usize,
        /// Destination zero-based entry index.
        to: usize,
    },

    /// Loads a page of listening history.
    LoadHistory {
        /// Paging query.
        query: PageQuery,
    },
    /// Triggers an immediate drain of the offline listening history outbox.
    FlushHistory,
}
