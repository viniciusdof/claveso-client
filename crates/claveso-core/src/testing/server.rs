use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::Bytes;
use claveso_sdk::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, AutoplaySeed, ConnectDevice, EnabledConnector,
    Favorite, FavoriteKind, HistoryEntry, Id, Invitations, ListenRule, Lyrics, NewHistoryEntry,
    Page, PlaylistDetail, PlaylistEntry, Related, SearchResults, SessionCommand, SessionState,
    Track, TranscodeProfile, UserListenRule, Waveform,
};
use claveso_sdk::{ConnectState, PlaybackOptions};

use super::gateway::FakeGatewayFactory;
use super::{ManualClock, TINY_PNG, renumber};
use crate::clock::Clock;
use crate::ports::GatewayFactory;
use crate::{CoreError, PlaylistExt};

/// Catalog and Connect state served by [`FakeServer`].
#[derive(Clone)]
pub struct Fixtures {
    /// Device id handed out on sign-in and used as this client's Connect identity.
    pub device_id: Id,
    /// Username reported by `me()`.
    pub username: String,
    /// Session state on Connect join.
    pub session: SessionState,
    /// Devices listed on Connect join; the entry matching `device_id` mirrors the join's `player` flag.
    pub devices: Vec<ConnectDevice>,
    /// Artist list.
    pub artists: Vec<Artist>,
    /// Artist pages by id.
    pub artist_details: Vec<ArtistDetail>,
    /// Album list.
    pub albums: Vec<Album>,
    /// Album pages by id; their tracks are also resolvable by id.
    pub album_details: Vec<AlbumDetail>,
    /// Extra tracks resolvable by id.
    pub tracks: Vec<Track>,
    /// Response to every search.
    pub search: SearchResults,
    /// Lyrics by track id.
    pub lyrics: HashMap<Id, Lyrics>,
    /// Analyzed waveforms by track id.
    pub waveforms: HashMap<Id, Waveform>,
    /// Cover bytes for every album, or `None` to answer not found.
    pub cover: Option<Bytes>,
    /// Initial playlists.
    pub playlists: Vec<PlaylistDetail>,
    /// Listening history page.
    pub history: Vec<HistoryEntry>,
    /// The user's favorites, newest first.
    pub favorites: Vec<Favorite>,
    /// Listen rule the fake server reports.
    pub listen_rule: UserListenRule,
    /// Pending Jam invitations on Connect join.
    pub invitations: Invitations,
    /// Enabled connectors advertised by `info()`.
    pub connectors: Vec<EnabledConnector>,
}

impl Default for Fixtures {
    fn default() -> Self {
        Self {
            device_id: Id::from(77),
            username: "alice".to_owned(),
            session: SessionState::default(),
            devices: Vec::new(),
            artists: Vec::new(),
            artist_details: Vec::new(),
            albums: Vec::new(),
            album_details: Vec::new(),
            tracks: Vec::new(),
            search: SearchResults::default(),
            lyrics: HashMap::new(),
            waveforms: HashMap::new(),
            cover: Some(Bytes::from_static(TINY_PNG)),
            playlists: Vec::new(),
            history: Vec::new(),
            favorites: Vec::new(),
            listen_rule: UserListenRule {
                rule: ListenRule {
                    min_track_ms: 30_000,
                    percent: 50,
                    max_ms: 240_000,
                },
                server: ListenRule {
                    min_track_ms: 30_000,
                    percent: 50,
                    max_ms: 240_000,
                },
                custom: false,
            },
            invitations: Invitations::default(),
            connectors: Vec::new(),
        }
    }
}

pub(super) enum RelatedResponse<T> {
    Missing,
    NotFound,
    Ready(Related<T>),
}

#[derive(Clone)]
pub(super) struct FakeArtistImage {
    pub(super) content_type: String,
    pub(super) bytes: Bytes,
    pub(super) etag: String,
}

/// In-memory `claveso-server` with failure knobs and call recording.
pub struct FakeServer {
    pub(super) clock: Mutex<Clock>,
    pub(super) fixtures: Fixtures,
    pub(super) playlists: Mutex<Vec<PlaylistDetail>>,
    pub(super) next_playlist_id: AtomicI64,
    pub(super) connect_tx: Mutex<Option<tokio::sync::watch::Sender<ConnectState>>>,
    pub(super) next_invitation_id: AtomicI64,
    pub(super) jam_invitations: Mutex<Invitations>,
    /// Jam mutations recorded by the fake gateway, in order.
    pub jam_calls: Mutex<Vec<String>>,
    /// Every Connect session command received, in order.
    pub connect_commands: Arc<Mutex<Vec<SessionCommand>>>,
    /// Listens accepted by `record_history`.
    pub recorded_history: Mutex<Vec<NewHistoryEntry>>,
    /// `(track_id, profile, start_ms)` of every transcode request.
    pub transcode_calls: Mutex<Vec<(Id, String, u64)>>,
    pub(super) transcode_profiles: Mutex<Vec<TranscodeProfile>>,
    pub(super) similar_artists: Mutex<HashMap<Id, Vec<Option<Related<Artist>>>>>,
    pub(super) top_tracks: Mutex<HashMap<Id, Vec<Option<Related<Track>>>>>,
    pub(super) similar_tracks: Mutex<HashMap<Id, Vec<Option<Related<Track>>>>>,
    /// `(seed, limit)` of every autoplay request.
    pub autoplay_calls: Mutex<Vec<(AutoplaySeed, Option<u32>)>>,
    /// `(track_id, options)` of every negotiated stream request.
    pub play_stream_calls: Mutex<Vec<(Id, PlaybackOptions)>>,
    /// `(track_id, chosen_profile, start_ms)` of every negotiated stream result.
    pub play_stream_results: Mutex<Vec<(Id, Option<String>, u64)>>,
    pub(super) fail_play_stream: Mutex<Option<CoreError>>,
    /// `(name, content)` of every playlist import.
    pub playlist_imports: Mutex<Vec<(Option<String>, String)>>,
    /// Playlist ids exported through the fake server.
    pub playlist_exports: Mutex<Vec<Id>>,
    pub(super) playlist_export_text: Mutex<String>,
    pub(super) playlist_import_error: Mutex<Option<CoreError>>,
    pub(super) playlist_export_error: Mutex<Option<CoreError>>,
    pub(super) autoplay_tracks: Mutex<Vec<Track>>,
    pub(super) autoplay_error: Mutex<Option<CoreError>>,
    /// Number of cover downloads served.
    pub cover_fetches: AtomicUsize,
    /// Number of artist image downloads served.
    pub artist_image_fetches: AtomicUsize,
    pub(super) artist_images: Mutex<HashMap<Id, FakeArtistImage>>,
    /// Makes artist image requests wait for `release_artist_image`.
    pub hold_artist_image: AtomicBool,
    /// Permits for held artist image requests.
    pub release_artist_image: tokio::sync::Semaphore,
    /// Favorite marks that were set or removed, in order.
    pub favorite_writes: Mutex<Vec<(FavoriteKind, Id, bool)>>,
    /// Number of album page lookups served.
    pub album_fetches: AtomicUsize,
    /// Number of artist page lookups served.
    pub artist_fetches: AtomicUsize,
    /// Number of track page lookups served.
    pub track_page_fetches: AtomicUsize,
    /// Number of single-track lookups served.
    pub track_fetches: AtomicUsize,
    /// Number of batch track lookups served.
    pub track_batch_fetches: AtomicUsize,
    /// Number of waveform lookups served.
    pub waveform_fetches: AtomicUsize,
    /// Whether the server advertises background analysis.
    pub analysis: AtomicBool,
    /// Whether the server advertises transcoding support.
    pub transcoding: AtomicBool,
    /// Set once `sign_out` is called.
    pub signed_out: AtomicBool,
    /// Makes `record_history` fail as if offline.
    pub fail_history: AtomicBool,
    /// Makes the pending invitations request fail.
    pub fail_invitations: AtomicBool,
    /// Makes server info requests fail.
    pub fail_info: AtomicBool,
    /// Makes invitations answer with HTTP 429 rate limiting.
    pub rate_limit_invites: AtomicBool,
    /// Tracks that make `record_history` reject the whole batch as invalid.
    pub rejected_history_tracks: Mutex<Vec<Id>>,
    /// Makes `tracks` fail as if the batch endpoint is unavailable.
    pub fail_track_batch: AtomicBool,
    /// Makes `album` block until `release_album` grants a permit.
    pub hold_album: AtomicBool,
    /// Permits for held `album` calls.
    pub release_album: tokio::sync::Semaphore,
    /// Makes `waveform` block until `release_waveform` grants a permit.
    pub hold_waveform: AtomicBool,
    /// Permits for held `waveform` calls.
    pub release_waveform: tokio::sync::Semaphore,
    /// Makes `record_history` block until `release_history` grants a permit.
    pub hold_history: AtomicBool,
    /// Permits for held `record_history` calls.
    pub release_history: tokio::sync::Semaphore,
    /// Caps items per list page; zero serves each list in one page.
    pub page_size: AtomicUsize,
}

impl FakeServer {
    /// Server serving `fixtures`.
    #[must_use]
    pub fn new(fixtures: Fixtures) -> Arc<Self> {
        let next_id = fixtures
            .playlists
            .iter()
            .map(|p| p.playlist.id.get())
            .max()
            .unwrap_or(0)
            + 1;
        Arc::new(Self {
            clock: Mutex::default(),
            playlists: Mutex::new(fixtures.playlists.clone()),
            next_playlist_id: AtomicI64::new(next_id),
            connect_tx: Mutex::new(None),
            next_invitation_id: AtomicI64::new(500),
            jam_invitations: Mutex::new(fixtures.invitations.clone()),
            fixtures,
            jam_calls: Mutex::new(Vec::new()),
            connect_commands: Arc::new(Mutex::new(Vec::new())),
            recorded_history: Mutex::new(Vec::new()),
            transcode_calls: Mutex::new(Vec::new()),
            transcode_profiles: Mutex::new(vec![TranscodeProfile {
                id: "opus-128".to_owned(),
                codec: "opus".to_owned(),
                container: "ogg".to_owned(),
                bitrate_kbps: 128,
            }]),
            similar_artists: Mutex::new(HashMap::new()),
            top_tracks: Mutex::new(HashMap::new()),
            similar_tracks: Mutex::new(HashMap::new()),
            autoplay_calls: Mutex::new(Vec::new()),
            play_stream_calls: Mutex::new(Vec::new()),
            play_stream_results: Mutex::new(Vec::new()),
            fail_play_stream: Mutex::new(None),
            autoplay_tracks: Mutex::new(Vec::new()),
            autoplay_error: Mutex::new(None),
            playlist_imports: Mutex::new(Vec::new()),
            playlist_exports: Mutex::new(Vec::new()),
            playlist_export_text: Mutex::new("#EXTM3U\n".to_owned()),
            playlist_import_error: Mutex::new(None),
            playlist_export_error: Mutex::new(None),
            cover_fetches: AtomicUsize::new(0),
            artist_image_fetches: AtomicUsize::new(0),
            artist_images: Mutex::new(HashMap::new()),
            hold_artist_image: AtomicBool::new(false),
            release_artist_image: tokio::sync::Semaphore::new(0),
            favorite_writes: Mutex::new(Vec::new()),
            album_fetches: AtomicUsize::new(0),
            artist_fetches: AtomicUsize::new(0),
            track_page_fetches: AtomicUsize::new(0),
            track_fetches: AtomicUsize::new(0),
            track_batch_fetches: AtomicUsize::new(0),
            waveform_fetches: AtomicUsize::new(0),
            analysis: AtomicBool::new(true),
            transcoding: AtomicBool::new(true),
            signed_out: AtomicBool::new(false),
            fail_history: AtomicBool::new(false),
            fail_invitations: AtomicBool::new(false),
            fail_info: AtomicBool::new(false),
            rate_limit_invites: AtomicBool::new(false),
            rejected_history_tracks: Mutex::new(Vec::new()),
            fail_track_batch: AtomicBool::new(false),
            hold_album: AtomicBool::new(false),
            release_album: tokio::sync::Semaphore::new(0),
            hold_waveform: AtomicBool::new(false),
            release_waveform: tokio::sync::Semaphore::new(0),
            hold_history: AtomicBool::new(false),
            release_history: tokio::sync::Semaphore::new(0),
            page_size: AtomicUsize::new(0),
        })
    }

    /// Makes later Connect sessions read `clock` instead of the system time.
    pub fn use_clock(&self, clock: &Arc<ManualClock>) {
        let clock = Arc::clone(clock);
        if let Ok(mut guard) = self.clock.lock() {
            *guard = Clock::new(move || clock.now_ms());
        }
    }

    /// Serves every list in pages of at most `size` items; zero serves a list in one page.
    pub fn set_page_size(&self, size: usize) {
        self.page_size.store(size, Ordering::SeqCst);
    }

    /// Gateway factory whose gateways all talk to this server.
    #[must_use]
    pub fn factory(self: &Arc<Self>) -> Arc<dyn GatewayFactory> {
        Arc::new(FakeGatewayFactory(Arc::clone(self)))
    }

    /// Whether Connect has received `command`.
    #[must_use]
    pub fn received(&self, command: &SessionCommand) -> bool {
        self.connect_commands
            .lock()
            .is_ok_and(|g| g.contains(command))
    }

    /// Simulates another client editing playlist `id`, invalidating cached revisions.
    pub fn bump_playlist_revision(&self, id: Id) {
        if let Ok(mut guard) = self.playlists()
            && let Some(detail) = guard.iter_mut().find(|p| p.playlist.id == id)
        {
            detail.playlist.revision += 1;
        }
    }

    /// Sets the similar-artist responses for `artist_id`; `None` answers not found.
    pub fn set_similar_artists(&self, artist_id: Id, responses: Vec<Option<Related<Artist>>>) {
        if let Ok(mut guard) = self.similar_artists.lock() {
            guard.insert(artist_id, responses);
        }
    }

    /// Sets the top-track responses for `artist_id`; `None` answers not found.
    pub fn set_artist_top_tracks(&self, artist_id: Id, responses: Vec<Option<Related<Track>>>) {
        if let Ok(mut guard) = self.top_tracks.lock() {
            guard.insert(artist_id, responses);
        }
    }

    /// Sets the similar-track responses for `track_id`; `None` answers not found.
    pub fn set_similar_tracks(&self, track_id: Id, responses: Vec<Option<Related<Track>>>) {
        if let Ok(mut guard) = self.similar_tracks.lock() {
            guard.insert(track_id, responses);
        }
    }

    /// Sets the image bytes, content type, and `ETag` returned for `artist_id`.
    pub fn set_artist_image(
        &self,
        artist_id: Id,
        content_type: &str,
        bytes: impl Into<Bytes>,
        etag: &str,
    ) {
        if let Ok(mut guard) = self.artist_images.lock() {
            guard.insert(
                artist_id,
                FakeArtistImage {
                    content_type: content_type.to_owned(),
                    bytes: bytes.into(),
                    etag: etag.to_owned(),
                },
            );
        }
    }

    /// Removes `artist_id`'s image so requests answer not found.
    pub fn remove_artist_image(&self, artist_id: Id) {
        if let Ok(mut guard) = self.artist_images.lock() {
            guard.remove(&artist_id);
        }
    }

    pub(super) fn artist_image(&self, artist_id: Id) -> Option<FakeArtistImage> {
        self.artist_images
            .lock()
            .ok()
            .and_then(|guard| guard.get(&artist_id).cloned())
    }

    /// Makes negotiated streaming fail with `error`, or succeed again with `None`.
    pub fn fail_play_stream(&self, error: Option<CoreError>) {
        if let Ok(mut guard) = self.fail_play_stream.lock() {
            *guard = error;
        }
    }

    pub(super) fn play_stream_error(&self) -> Option<CoreError> {
        self.fail_play_stream
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    /// Sets the M3U8 text returned by playlist export.
    pub fn set_playlist_export_text(&self, text: &str) {
        if let Ok(mut guard) = self.playlist_export_text.lock() {
            text.clone_into(&mut guard);
        }
    }

    /// Makes playlist import fail with `error`, or succeed again with `None`.
    pub fn fail_playlist_import(&self, error: Option<CoreError>) {
        if let Ok(mut guard) = self.playlist_import_error.lock() {
            *guard = error;
        }
    }

    /// Makes playlist export fail with `error`, or succeed again with `None`.
    pub fn fail_playlist_export(&self, error: Option<CoreError>) {
        if let Ok(mut guard) = self.playlist_export_error.lock() {
            *guard = error;
        }
    }

    pub(super) fn playlist_export_text(&self) -> String {
        self.playlist_export_text
            .lock()
            .map_or_else(|_| String::new(), |guard| guard.clone())
    }

    pub(super) fn playlist_import_error(&self) -> Option<CoreError> {
        self.playlist_import_error
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub(super) fn playlist_export_error(&self) -> Option<CoreError> {
        self.playlist_export_error
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    /// Sets the tracks autoplay returns and appends to the fake Connect queue.
    pub fn set_autoplay_tracks(&self, tracks: Vec<Track>) {
        if let Ok(mut guard) = self.autoplay_tracks.lock() {
            *guard = tracks;
        }
    }

    /// Makes autoplay fail with `error`, or succeed again with `None`.
    pub fn fail_autoplay(&self, error: Option<CoreError>) {
        if let Ok(mut guard) = self.autoplay_error.lock() {
            *guard = error;
        }
    }

    pub(super) fn autoplay_tracks(&self) -> Vec<Track> {
        self.autoplay_tracks
            .lock()
            .map_or_else(|_| Vec::new(), |guard| guard.clone())
    }

    pub(super) fn autoplay_error(&self) -> Option<CoreError> {
        self.autoplay_error
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    /// Replaces the transcode profiles advertised and accepted by the fake server.
    pub fn set_transcode_profiles(&self, profiles: Vec<TranscodeProfile>) {
        if let Ok(mut guard) = self.transcode_profiles.lock() {
            *guard = profiles;
        }
    }

    pub(super) fn transcode_profiles(&self) -> Vec<TranscodeProfile> {
        self.transcode_profiles
            .lock()
            .map_or_else(|_| Vec::new(), |guard| guard.clone())
    }

    /// Replaces playlist `detail.playlist.id`, or adds it when absent.
    pub fn replace_playlist(&self, detail: PlaylistDetail) {
        if let Ok(mut guard) = self.playlists() {
            if let Some(existing) = guard
                .iter_mut()
                .find(|p| p.playlist.id == detail.playlist.id)
            {
                *existing = detail;
            } else {
                guard.push(detail);
            }
        }
    }

    /// Removes playlist `id`, as a scan can when its file disappears.
    pub fn remove_playlist(&self, id: Id) {
        if let Ok(mut guard) = self.playlists() {
            guard.retain(|p| p.playlist.id != id);
        }
    }

    pub(super) fn next_related<T: Clone>(
        map: &Mutex<HashMap<Id, Vec<Option<Related<T>>>>>,
        id: Id,
    ) -> RelatedResponse<T> {
        let Ok(mut guard) = map.lock() else {
            return RelatedResponse::Missing;
        };
        let Some(queue) = guard.get_mut(&id) else {
            return RelatedResponse::Missing;
        };
        let next = if queue.len() > 1 {
            queue.remove(0)
        } else {
            queue.first().cloned().flatten()
        };
        next.map_or(RelatedResponse::NotFound, RelatedResponse::Ready)
    }

    pub(super) fn find_track(&self, id: Id) -> Option<Track> {
        self.fixtures
            .album_details
            .iter()
            .flat_map(|d| &d.tracks)
            .chain(&self.fixtures.tracks)
            .find(|t| t.id == id)
            .cloned()
    }

    pub(super) fn playlists(&self) -> Result<MutexGuard<'_, Vec<PlaylistDetail>>, CoreError> {
        self.playlists
            .lock()
            .map_err(|_| CoreError::Storage("fake playlists lock poisoned".to_owned()))
    }

    pub(super) fn edit_playlist(
        &self,
        id: Id,
        revision: i64,
        edit: impl FnOnce(&mut PlaylistDetail),
    ) -> Result<PlaylistDetail, CoreError> {
        let mut guard = self.playlists()?;
        let detail = guard
            .iter_mut()
            .find(|p| p.playlist.id == id)
            .ok_or_else(|| CoreError::NotFound("playlist".to_owned()))?;
        if detail.playlist.is_read_only() {
            return Err(CoreError::PlaylistReadOnly);
        }
        if detail.playlist.revision != revision {
            return Err(CoreError::Conflict);
        }
        edit(detail);
        renumber(detail);
        detail.playlist.revision += 1;
        Ok(detail.clone())
    }

    pub(super) fn entries_for(&self, tracks: &[Id]) -> Vec<PlaylistEntry> {
        tracks
            .iter()
            .map(|&track_id| PlaylistEntry {
                position: 0,
                track_id,
                track: self.find_track(track_id),
            })
            .collect()
    }

    pub(super) fn jam_invitations(&self) -> Invitations {
        self.jam_invitations
            .lock()
            .map_or_else(|_| Invitations::default(), |guard| guard.clone())
    }

    pub(super) fn update_jam_invitations(&self, edit: impl FnOnce(&mut Invitations)) {
        let updated = self.jam_invitations.lock().map_or_else(
            |_| Invitations::default(),
            |mut guard| {
                edit(&mut guard);
                guard.clone()
            },
        );
        if let Ok(guard) = self.connect_tx.lock()
            && let Some(tx) = guard.as_ref()
        {
            tx.send_modify(|state| state.invitations = updated);
        }
    }

    pub(super) fn record_jam(&self, call: String) {
        if let Ok(mut guard) = self.jam_calls.lock() {
            guard.push(call);
        }
    }
}

pub(super) fn page<T>(server: &FakeServer, offset: Option<i64>, items: Vec<T>) -> Page<T> {
    let size = server.page_size.load(Ordering::SeqCst);
    let total = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let start = usize::try_from(offset.unwrap_or(0))
        .unwrap_or(0)
        .min(items.len());
    let items: Vec<T> = if size == 0 {
        items.into_iter().skip(start).collect()
    } else {
        items.into_iter().skip(start).take(size).collect()
    };
    Page {
        items,
        total,
        offset: i64::try_from(start).unwrap_or(i64::MAX),
        limit: i64::try_from(size).unwrap_or(i64::MAX),
    }
}
