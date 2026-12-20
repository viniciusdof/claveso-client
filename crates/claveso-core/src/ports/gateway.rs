use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use claveso_sdk::ConnectState;
use claveso_sdk::PlaybackOptions;
use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistListQuery, AutoplayResult, AutoplaySeed,
    CurrentUser, Favorite, FavoriteKind, HistoryEntry, HistoryReceipt, Id, Invitation, Invitations,
    ListQuery, Lyrics, MemberRole, NewHistoryEntry, Page, PageQuery, Playlist, PlaylistDetail,
    Related, RelatedQuery, SearchQuery, SearchResults, ServerInfo, SessionCommand, SignInResponse,
    SmartRules, Track, TrackListQuery, UserListenRule, Waveform,
};
use tokio::sync::watch;

use super::AudioSource;
use crate::CoreError;

/// Image payload returned by album cover and artist image calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverPayload {
    /// MIME content type.
    pub content_type: String,
    /// Encoded image bytes.
    pub bytes: Bytes,
    /// Validator to send back as `if_none_match`; changes when the cover is replaced.
    pub etag: Option<String>,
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

    /// Invites another user to the current session.
    async fn invite(&self, username: &str, role: MemberRole) -> Result<Invitation, CoreError>;

    /// Fetches pending invitations to and from the signed-in user.
    async fn invitations(&self) -> Result<Invitations, CoreError>;

    /// Accepts a pending Jam invitation.
    async fn accept_invitation(&self, id: Id) -> Result<(), CoreError>;

    /// Declines a received invitation or cancels one sent by this user.
    async fn dismiss_invitation(&self, id: Id) -> Result<(), CoreError>;

    /// Changes a guest's role in the user's session.
    async fn set_member_role(&self, user_id: Id, role: MemberRole) -> Result<(), CoreError>;

    /// Removes a guest from the user's session.
    async fn remove_member(&self, user_id: Id) -> Result<(), CoreError>;

    /// Ends the user's Jam and cancels its invitations.
    async fn end_jam(&self) -> Result<(), CoreError>;

    /// Leaves the Jam the user joined.
    async fn leave_jam(&self) -> Result<(), CoreError>;

    /// Fetches a page of artists.
    async fn artists(&self, query: &ArtistListQuery) -> Result<Page<Artist>, CoreError>;

    /// Fetches an artist and their albums.
    async fn artist(&self, id: Id) -> Result<ArtistDetail, CoreError>;

    /// Fetches artists similar to `artist_id`.
    async fn similar_artists(
        &self,
        artist_id: Id,
        query: &RelatedQuery,
    ) -> Result<Related<Artist>, CoreError>;

    /// Fetches `artist_id`'s top tracks.
    async fn top_tracks(
        &self,
        artist_id: Id,
        query: &RelatedQuery,
    ) -> Result<Related<Track>, CoreError>;

    /// Fetches tracks similar to `track_id`.
    async fn similar_tracks(
        &self,
        track_id: Id,
        query: &RelatedQuery,
    ) -> Result<Related<Track>, CoreError>;

    /// Picks tracks for `seed` and appends them to the Connect queue on the server.
    async fn autoplay(
        &self,
        seed: AutoplaySeed,
        limit: Option<u32>,
    ) -> Result<AutoplayResult, CoreError>;

    /// Fetches a page of albums.
    async fn albums(&self, query: &ListQuery) -> Result<Page<Album>, CoreError>;

    /// Fetches an album and its tracks.
    async fn album(&self, id: Id) -> Result<AlbumDetail, CoreError>;

    /// Adds or removes the user's favorite mark on a track, album, or artist.
    async fn set_favorite(
        &self,
        kind: FavoriteKind,
        id: Id,
        favorite: bool,
    ) -> Result<(), CoreError>;

    /// Fetches a page of tracks, by title.
    async fn tracks_page(&self, query: &TrackListQuery) -> Result<Page<Track>, CoreError>;

    /// Lists the genres of the tracks the user can access.
    async fn genres(&self) -> Result<Vec<String>, CoreError>;

    /// Fetches the listen rule that applies to the signed-in user.
    async fn listen_rule(&self) -> Result<UserListenRule, CoreError>;

    /// Fetches the user's favorites, newest first.
    async fn favorites(&self, query: &PageQuery) -> Result<Page<Favorite>, CoreError>;

    /// Fetches several tracks in one request.
    async fn tracks(&self, ids: &[Id]) -> Result<Vec<Track>, CoreError>;

    /// Fetches a single track.
    async fn track(&self, id: Id) -> Result<Track, CoreError>;

    /// Searches artists, albums, and tracks.
    async fn search(&self, query: &SearchQuery) -> Result<SearchResults, CoreError>;

    /// Fetches lyrics for a track.
    async fn lyrics(&self, id: Id) -> Result<Option<Lyrics>, CoreError>;

    /// Fetches the waveform for a track, or `None` when the server has not analyzed it.
    async fn waveform(&self, id: Id) -> Result<Option<Waveform>, CoreError>;

    /// Fetches an album cover image, or `None` when `if_none_match` still matches it.
    async fn album_cover(
        &self,
        album_id: Id,
        size: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Result<Option<CoverPayload>, CoreError>;

    /// Fetches an artist image, or `None` when unchanged (`304`) or the artist has no image.
    async fn artist_image(
        &self,
        artist_id: Id,
        size: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Result<Option<CoverPayload>, CoreError>;

    /// Fetches a page of user playlists.
    async fn playlists(&self, query: &PageQuery) -> Result<Page<Playlist>, CoreError>;

    /// Fetches a playlist and its entries.
    async fn playlist(&self, id: Id) -> Result<PlaylistDetail, CoreError>;

    /// Creates a new playlist.
    async fn create_playlist(&self, name: &str, tracks: &[Id])
    -> Result<PlaylistDetail, CoreError>;

    /// Creates a smart playlist whose entries are the tracks matching `rules`.
    async fn create_smart_playlist(
        &self,
        name: &str,
        rules: &SmartRules,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Replaces the rules of a smart playlist still at `revision`.
    async fn set_playlist_rules(
        &self,
        id: Id,
        revision: i64,
        rules: &SmartRules,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Renames a playlist still at `revision`.
    async fn rename_playlist(
        &self,
        id: Id,
        revision: i64,
        name: &str,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Deletes a playlist.
    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError>;

    /// Imports an M3U/M3U8 playlist.
    async fn import_playlist(
        &self,
        name: Option<&str>,
        content: &str,
    ) -> Result<PlaylistDetail, CoreError>;

    /// Exports a playlist as M3U8 text.
    async fn export_playlist(&self, id: Id) -> Result<String, CoreError>;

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

    /// Opens a negotiated direct or transcoded stream using `options`.
    async fn play_stream(
        &self,
        track_id: Id,
        options: &PlaybackOptions,
    ) -> Result<AudioSource, CoreError>;
}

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
