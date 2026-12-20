//! Commands dispatched from frontends into `claveso-core`.

use std::fmt;

use claveso_sdk::protocol::{
    ArtistListQuery, AutoplaySeed, FavoriteKind, Id, ListQuery, MemberRole, PageQuery, Repeat,
    SearchQuery, SmartRules, TrackListQuery,
};

use crate::config::{AudioQuality, ProfileId, ReplayGainMode};
use crate::error::CoreError;
use crate::i18n::Locale;
use crate::theme::ThemeVariant;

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

impl Command {
    /// Builds [`Command::SignIn`] from raw form fields, labeling the profile with the URL when blank.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SignInIncomplete`] when the URL, username, or password is blank.
    pub fn sign_in_form(
        url: &str,
        username: &str,
        password: SecretString,
        label: &str,
    ) -> Result<Self, CoreError> {
        let base_url = url.trim();
        let username = username.trim();
        if base_url.is_empty() || username.is_empty() || password.expose().is_empty() {
            return Err(CoreError::SignInIncomplete);
        }
        let label = match label.trim() {
            "" => base_url,
            label => label,
        };
        Ok(Self::SignIn {
            profile_id: ProfileId::slugify(label, base_url)?,
            label: label.to_owned(),
            base_url: base_url.to_owned(),
            username: username.to_owned(),
            password,
            device_name: None,
        })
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
    /// Seeks relative to the latest session position.
    SeekBy {
        /// Signed offset in milliseconds.
        delta_ms: i64,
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
    /// Changes session volume relative to the latest session volume, clamped to `0..=100`.
    AdjustVolume {
        /// Signed percentage offset.
        delta: i8,
    },
    /// Enables or disables queue shuffle.
    SetShuffle {
        /// Whether shuffle is enabled.
        enabled: bool,
    },
    /// Flips shuffle relative to the latest session state.
    ToggleShuffle,
    /// Sets the repeat mode.
    SetRepeat {
        /// Target repeat mode.
        repeat: Repeat,
    },
    /// Cycles repeat `Off -> All -> One -> Off` from the latest session state.
    CycleRepeat,
    /// Transfers playback to another Connect device.
    TransferTo {
        /// Target Connect device identifier.
        device_id: Id,
    },
    /// Invites another user to the current session, starting or extending a Jam.
    InviteToSession {
        /// Username to invite.
        username: String,
        /// Role the invited user receives on joining.
        role: MemberRole,
    },
    /// Accepts a pending Jam invitation and moves this user's devices there.
    AcceptInvitation {
        /// Invitation identifier.
        id: Id,
    },
    /// Declines a received invitation or cancels one this user sent.
    DismissInvitation {
        /// Invitation identifier.
        id: Id,
    },
    /// Changes a guest's role in the current Jam.
    SetMemberRole {
        /// Guest user identifier.
        user_id: Id,
        /// New role.
        role: MemberRole,
    },
    /// Removes a guest from the current Jam.
    RemoveMember {
        /// Guest user identifier.
        user_id: Id,
    },
    /// Ends the Jam, sending every guest home and cancelling invitations.
    EndJam,
    /// Leaves the Jam this user joined and returns to their own session.
    LeaveJam,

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
    /// Applies and persists the UI theme variant.
    SetTheme {
        /// Theme variant to apply.
        variant: ThemeVariant,
    },
    /// Toggles the persisted UI theme relative to the current setting.
    ToggleTheme,
    /// Persists the interface language; `None` follows the OS.
    SetLocale {
        /// Language to use.
        locale: Option<Locale>,
    },
    /// Persists whether the seek bar draws the analyzed waveform.
    SetWaveform {
        /// Whether to load and draw waveforms.
        enabled: bool,
    },
    /// Re-reads the local output devices into [`crate::PlaybackLocalState::output_devices`].
    RefreshOutputDevices,
    /// Moves local playback to a device and persists the choice.
    SetOutputDevice {
        /// Device id from `output_devices`; `None` follows the OS default device.
        device: Option<String>,
    },
    /// Re-reads cache usage into [`crate::AppSnapshot::cache`].
    RefreshCacheUsage,
    /// Persists a new cover cache budget and evicts down to it.
    SetCacheLimit {
        /// Budget in MiB.
        max_size_mb: u64,
    },
    /// Deletes cached covers and metadata; never touches profiles, tokens, or pending history.
    ClearCache,
    /// Adjusts the `ReplayGain` preamp relative to the persisted value.
    AdjustPreamp {
        /// Offset in dB to add; the result is clamped to the accepted range.
        delta_db: f64,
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
    /// Loads artists similar to an artist.
    LoadSimilarArtists {
        /// Seed artist identifier.
        artist_id: Id,
    },
    /// Loads an artist's top tracks.
    LoadArtistTopTracks {
        /// Artist identifier.
        artist_id: Id,
    },
    /// Loads a page of albums.
    LoadAlbums {
        /// Paging and library filter query.
        query: ListQuery,
    },
    /// Loads a page of tracks, by title.
    LoadTracks {
        /// Paging and filter query.
        query: TrackListQuery,
    },
    /// Loads the genres of the tracks the user can access.
    LoadGenres,
    /// Loads a page of the user's favorites, newest first.
    LoadFavorites {
        /// Paging query.
        query: PageQuery,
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
    /// Loads tracks similar to a track.
    LoadSimilarTracks {
        /// Seed track identifier.
        track_id: Id,
    },
    /// Cancels pending related-catalog requests after leaving their route.
    DiscardRelated,
    /// Asks the server to pick tracks from `seed` and append them to the Connect queue.
    Autoplay {
        /// What guides the selection.
        seed: AutoplaySeed,
        /// Tracks to pick, 1 to 50; `None` uses the server default.
        limit: Option<u32>,
    },
    /// Searches artists, albums, and tracks.
    Search {
        /// Full-text search query.
        query: SearchQuery,
    },
    /// Adds or removes the user's favorite mark.
    SetFavorite {
        /// What the favorite points at.
        kind: FavoriteKind,
        /// Identifier of the track, album, or artist.
        id: Id,
        /// Whether it should be favorited.
        favorite: bool,
    },
    /// Ensures an album cover is cached on disk and emits [`crate::Event::CoverReady`].
    LoadCover {
        /// Album identifier.
        album_id: Id,
        /// Optional longest side in pixels (`256`, `512`, or original when `None`).
        size: Option<u32>,
    },
    /// Ensures an artist image is cached on disk and emits [`crate::Event::ArtistImageReady`].
    LoadArtistImage {
        /// Artist identifier.
        artist_id: Id,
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
    /// Creates a smart playlist whose entries are the tracks matching `rules`.
    CreateSmartPlaylist {
        /// Playlist name.
        name: String,
        /// Rules evaluated on every read.
        rules: SmartRules,
    },
    /// Replaces the rules of a smart playlist.
    SetPlaylistRules {
        /// Playlist identifier.
        id: Id,
        /// New rules.
        rules: SmartRules,
    },
    /// Renames an existing playlist.
    RenamePlaylist {
        /// Playlist identifier.
        id: Id,
        /// New playlist name.
        name: String,
    },
    /// Imports an M3U/M3U8 playlist from `content`, optionally naming it.
    ImportPlaylist {
        /// Optional playlist name; the server picks a default when absent.
        name: Option<String>,
        /// M3U/M3U8 text, at most 2 MiB.
        content: String,
    },
    /// Exports a playlist as M3U8 text.
    ExportPlaylist {
        /// Playlist identifier.
        id: Id,
    },
    /// Deletes a playlist.
    DeletePlaylist {
        /// Playlist identifier.
        id: Id,
    },
    /// Appends tracks to a playlist.
    AddToPlaylist {
        /// Playlist identifier.
        id: Id,
        /// Track identifiers to append.
        tracks: Vec<Id>,
    },
    /// Removes a track entry from a playlist at `position`.
    RemoveFromPlaylist {
        /// Playlist identifier.
        id: Id,
        /// Zero-based entry index.
        position: usize,
    },
    /// Moves a playlist entry from `from` to `to`.
    MoveInPlaylist {
        /// Playlist identifier.
        id: Id,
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
