//! Events emitted asynchronously from `claveso-core` to subscribed frontends.

use std::path::PathBuf;

use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, HistoryEntry, Id, Lyrics, Page, Playlist,
    PlaylistDetail, SearchResults, Track,
};

use crate::{CoreError, RequestId};

/// Notification or query result produced by `claveso-core`.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Signals that [`crate::CoreHandle::snapshot`] has a new state.
    StateChanged,

    /// [`crate::Command::SignIn`] succeeded and the profile is active.
    SignedIn {
        /// Correlated command request id.
        request_id: RequestId,
    },

    /// Page of artists returned for a [`crate::Command::LoadArtists`] request.
    ArtistsLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Page of artists.
        page: Page<Artist>,
    },
    /// Artist detail returned for [`crate::Command::LoadArtist`].
    ArtistLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Artist and albums.
        detail: Box<ArtistDetail>,
    },
    /// Page of albums returned for [`crate::Command::LoadAlbums`].
    AlbumsLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Page of albums.
        page: Page<Album>,
    },
    /// Album detail returned for [`crate::Command::LoadAlbum`].
    AlbumLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Album and tracks.
        detail: Box<AlbumDetail>,
    },
    /// Track returned for [`crate::Command::LoadTrack`].
    TrackLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Track metadata.
        track: Box<Track>,
    },
    /// Search results returned for [`crate::Command::Search`].
    SearchCompleted {
        /// Correlated command request id.
        request_id: RequestId,
        /// Submitted query text.
        query: String,
        /// Matched artists, albums, and tracks.
        results: Box<SearchResults>,
    },
    /// Page of playlists returned for [`crate::Command::LoadPlaylists`].
    PlaylistsLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Page of playlists.
        page: Page<Playlist>,
    },
    /// Playlist detail returned for [`crate::Command::LoadPlaylist`].
    PlaylistLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Playlist and entries.
        detail: Box<PlaylistDetail>,
    },
    /// Updated playlist after create, rename, add, remove, or move.
    PlaylistUpdated {
        /// Correlated command request id.
        request_id: RequestId,
        /// Updated playlist and entries.
        detail: Box<PlaylistDetail>,
    },
    /// Confirmation that a playlist was deleted.
    PlaylistDeleted {
        /// Correlated command request id.
        request_id: RequestId,
        /// Deleted playlist identifier.
        id: Id,
    },
    /// Page of listening history returned for [`crate::Command::LoadHistory`].
    HistoryLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Page of history entries.
        page: Page<HistoryEntry>,
    },
    /// Album cover cached on disk and ready to display.
    CoverReady {
        /// Correlated command request id.
        request_id: RequestId,
        /// Album identifier.
        album_id: Id,
        /// Requested longest side in pixels, or original when `None`.
        size: Option<u32>,
        /// Path to the cached image file.
        path: PathBuf,
    },
    /// Lyrics returned for a track (`None` when the track has no lyrics).
    LyricsLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Track identifier.
        track_id: Id,
        /// Synced or plain lyrics when available.
        lyrics: Option<Lyrics>,
    },

    /// Non-error informational notice for the UI.
    Notice {
        /// Human-readable message.
        message: String,
    },
    /// Error from a dispatched command or background task.
    Error {
        /// Correlated request id when caused by a specific command.
        request_id: Option<RequestId>,
        /// Structured error value.
        error: CoreError,
    },
}
