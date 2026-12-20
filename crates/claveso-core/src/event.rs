//! Events emitted asynchronously from `claveso-core` to subscribed frontends.

use std::path::PathBuf;

use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, Favorite, FavoriteKind, HistoryEntry, Id, Lyrics,
    Page, Playlist, PlaylistDetail, Related, SearchResults, Track,
};

use crate::{CoreError, RequestId};

/// Notification or query result produced by `claveso-core`.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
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
    /// Similar artists returned for [`crate::Command::LoadSimilarArtists`].
    SimilarArtistsLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Seed artist identifier.
        artist_id: Id,
        /// Related artists, sources, and pending flag.
        related: Related<Artist>,
    },
    /// An artist's top tracks returned for [`crate::Command::LoadArtistTopTracks`].
    ArtistTopTracksLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Seed artist identifier.
        artist_id: Id,
        /// Related tracks, sources, and pending flag.
        related: Related<Track>,
    },
    /// Similar tracks returned for [`crate::Command::LoadSimilarTracks`].
    SimilarTracksLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Seed track identifier.
        track_id: Id,
        /// Related tracks, sources, and pending flag.
        related: Related<Track>,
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
    /// Page of tracks returned for [`crate::Command::LoadTracks`].
    TracksLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Page of tracks.
        page: Page<Track>,
    },
    /// Genres returned for [`crate::Command::LoadGenres`].
    GenresLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Genre names, sorted.
        genres: Vec<String>,
    },
    /// Page of favorites returned for [`crate::Command::LoadFavorites`].
    FavoritesLoaded {
        /// Correlated command request id.
        request_id: RequestId,
        /// Tracks, albums, and artists mixed newest first.
        page: Page<Favorite>,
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
    /// Updated playlist after create, rename, add, remove, move, or a rules change.
    PlaylistUpdated {
        /// Correlated command request id.
        request_id: RequestId,
        /// Updated playlist and entries.
        detail: Box<PlaylistDetail>,
    },
    /// M3U8 text returned for [`crate::Command::ExportPlaylist`].
    PlaylistExported {
        /// Correlated command request id.
        request_id: RequestId,
        /// Exported playlist identifier.
        id: Id,
        /// M3U8 contents.
        content: String,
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
    /// Autoplay completed and the server returned the tracks it appended to the queue.
    AutoplayCompleted {
        /// Correlated command request id.
        request_id: RequestId,
        /// Tracks appended to the Connect queue; empty when nothing matched.
        tracks: Vec<Track>,
    },
    /// A Jam command completed and the snapshot has the updated invitations.
    JamUpdated {
        /// Correlated request id.
        request_id: RequestId,
    },
    /// Favorite mark changed after [`crate::Command::SetFavorite`].
    FavoriteChanged {
        /// Correlated command request id.
        request_id: RequestId,
        /// What the favorite points at.
        kind: FavoriteKind,
        /// Identifier of the track, album, or artist.
        id: Id,
        /// Whether it is now favorited.
        favorite: bool,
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
    /// Artist image cached on disk and ready to display.
    ArtistImageReady {
        /// Correlated command request id.
        request_id: RequestId,
        /// Artist identifier.
        artist_id: Id,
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

    /// Error from a dispatched command or background task.
    Error {
        /// Correlated request id when caused by a specific command.
        request_id: Option<RequestId>,
        /// Structured error value.
        error: CoreError,
    },
}
