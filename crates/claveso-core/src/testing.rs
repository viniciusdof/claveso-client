//! Offline fakes shared by the client test suites behind the `test-support` feature.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use bytes::Bytes;
use claveso_sdk::{ConnectState, ConnectStatus as SdkConnectStatus};
use tokio::sync::watch;
use uuid::Uuid;

use crate::clock::Clock;
use crate::ports::{CoverPayload, GatewayConnect, GatewayFactory, ServerGateway};
use crate::protocol::{
    Album, AlbumDetail, AlbumRef, Artist, ArtistDetail, ArtistListQuery, ArtistRef, ConnectDevice,
    CurrentUser, DeviceStatus, Favorite, FavoriteKind, HistoryEntry, HistoryReceipt, Id,
    Invitations, ListQuery, ListenRule, Lyrics, LyricsText, NewHistoryEntry, Page, PageQuery,
    Playback, Playlist, PlaylistDetail, PlaylistEntry, SearchQuery, SearchResults, ServerFeatures,
    ServerInfo, SessionCommand, SessionState, SignInResponse, SmartRules, SyncedLine, Track,
    TrackListQuery, TranscodeProfile, UserListenRule, Waveform,
};
use crate::{
    AudioBackend, AudioEvent, AudioEventSink, AudioSource, AudioStreamReader, CoreError,
    MediaCommand, MediaCommandSink, MediaControls, MediaMetadata, MediaPlaybackState, OutputDevice,
};

/// Unique per call, so parallel tests never share profile data.
#[must_use]
pub fn temp_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("claveso-{label}-{}", Uuid::new_v4()))
}

/// Clock that only moves when a test advances it.
#[derive(Debug)]
pub struct ManualClock(AtomicI64);

impl ManualClock {
    /// Clock stopped at the current system time.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(crate::clock::now_unix_ms())))
    }

    /// Current time in Unix milliseconds.
    #[must_use]
    pub fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    /// Moves the clock forward by `ms`.
    pub fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

/// A valid 1x1 PNG so image decoders accept fake covers.
pub const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Token every fake sign-in returns.
pub const FAKE_TOKEN: &str = "fake-device-token";

/// Validator the fake cover endpoint returns.
pub const FAKE_COVER_ETAG: &str = "\"fake-cover\"";

/// Artist reference fixture.
#[must_use]
pub fn artist_ref(id: i64, name: &str) -> ArtistRef {
    ArtistRef {
        id: Id::from(id),
        name: name.to_owned(),
    }
}

/// Artist fixture.
#[must_use]
pub fn artist(id: i64, name: &str) -> Artist {
    Artist {
        id: Id::from(id),
        name: name.to_owned(),
        sort_name: None,
        musicbrainz_id: None,
        favorite: false,
    }
}

/// Album fixture with a cover and no tracks.
#[must_use]
pub fn album(id: i64, title: &str, by: &ArtistRef) -> Album {
    Album {
        id: Id::from(id),
        library_id: Id::from(1),
        title: title.to_owned(),
        sort_title: None,
        artists: vec![by.clone()],
        release_date: None,
        is_compilation: false,
        has_cover: true,
        track_count: 0,
        duration_ms: 0,
        musicbrainz_release_id: None,
        musicbrainz_release_group_id: None,
        favorite: false,
    }
}

/// Four-minute 16/44.1 FLAC track fixture on `on`.
#[must_use]
pub fn track(id: i64, title: &str, on: &Album) -> Track {
    Track {
        id: Id::from(id),
        library_id: Id::from(1),
        title: title.to_owned(),
        artists: on.artists.clone(),
        credits: Vec::new(),
        album: Some(AlbumRef {
            id: on.id,
            title: on.title.clone(),
            has_cover: true,
        }),
        track_number: Some(1),
        track_total: None,
        disc_number: Some(1),
        disc_total: None,
        disc_subtitle: None,
        duration_ms: 240_000,
        format: "flac".to_owned(),
        bitrate_kbps: Some(900),
        sample_rate_hz: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        genres: Vec::new(),
        isrc: None,
        musicbrainz_recording_id: None,
        musicbrainz_track_id: None,
        replay_gain: None,
        has_lyrics: false,
        favorite: false,
    }
}

/// Album detail whose counts match `tracks`.
#[must_use]
pub fn album_detail(mut album: Album, tracks: Vec<Track>) -> AlbumDetail {
    album.track_count = i64::try_from(tracks.len()).unwrap_or(i64::MAX);
    album.duration_ms = tracks.iter().map(|t| t.duration_ms).sum();
    AlbumDetail {
        album,
        tracks,
        description: None,
        url: None,
    }
}

/// Revision-1 playlist holding `tracks`.
#[must_use]
pub fn playlist(id: i64, name: &str, tracks: &[Track]) -> PlaylistDetail {
    let mut detail = PlaylistDetail {
        playlist: Playlist {
            id: Id::from(id),
            name: name.to_owned(),
            track_count: None,
            duration_ms: None,
            revision: 1,
            created_at: 1,
            updated_at: 1,
            rules: None,
        },
        entries: tracks
            .iter()
            .map(|t| PlaylistEntry {
                position: 0,
                track_id: t.id,
                track: Some(t.clone()),
            })
            .collect(),
    };
    renumber(&mut detail);
    detail
}

/// Synced lyrics from `(start_ms, text)` pairs.
#[must_use]
pub fn synced_lyrics(lines: &[(u64, &str)]) -> Lyrics {
    Lyrics {
        source: "sidecar".to_owned(),
        text: LyricsText::Synced {
            lines: lines
                .iter()
                .map(|(start_ms, text)| SyncedLine {
                    start_ms: *start_ms,
                    text: (*text).to_owned(),
                })
                .collect(),
        },
    }
}

/// Connect device fixture owned by user 1.
#[must_use]
pub fn device(id: i64, name: &str, player: bool) -> ConnectDevice {
    ConnectDevice {
        id: Id::from(id),
        name: name.to_owned(),
        player,
        user_id: Id::from(1),
        shared: false,
        status: DeviceStatus::InSession,
    }
}

fn renumber(detail: &mut PlaylistDetail) {
    for (position, entry) in detail.entries.iter_mut().enumerate() {
        entry.position = position;
    }
    detail.playlist.track_count = Some(i64::try_from(detail.entries.len()).unwrap_or(i64::MAX));
    detail.playlist.duration_ms = Some(
        detail
            .entries
            .iter()
            .filter_map(|e| e.track.as_ref())
            .map(|t| t.duration_ms)
            .sum(),
    );
}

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
        }
    }
}

/// In-memory `claveso-server` with failure knobs and call recording.
pub struct FakeServer {
    clock: Mutex<Clock>,
    fixtures: Fixtures,
    playlists: Mutex<Vec<PlaylistDetail>>,
    next_playlist_id: AtomicI64,
    /// Every Connect session command received, in order.
    pub connect_commands: Arc<Mutex<Vec<SessionCommand>>>,
    /// Listens accepted by `record_history`.
    pub recorded_history: Mutex<Vec<NewHistoryEntry>>,
    /// `(track_id, profile, start_ms)` of every transcode request.
    pub transcode_calls: Mutex<Vec<(Id, String, u64)>>,
    /// Number of cover downloads served.
    pub cover_fetches: AtomicUsize,
    /// Favorite marks that were set or removed, in order.
    pub favorite_writes: Mutex<Vec<(FavoriteKind, Id, bool)>>,
    /// Number of single-track lookups served.
    pub track_fetches: AtomicUsize,
    /// Number of batch track lookups served.
    pub track_batch_fetches: AtomicUsize,
    /// Number of waveform lookups served.
    pub waveform_fetches: AtomicUsize,
    /// Whether the server advertises background analysis.
    pub analysis: AtomicBool,
    /// Set once `sign_out` is called.
    pub signed_out: AtomicBool,
    /// Makes `record_history` fail as if offline.
    pub fail_history: AtomicBool,
    /// Tracks that make `record_history` reject the whole batch as invalid.
    pub rejected_history_tracks: Mutex<Vec<Id>>,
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
            fixtures,
            connect_commands: Arc::new(Mutex::new(Vec::new())),
            recorded_history: Mutex::new(Vec::new()),
            transcode_calls: Mutex::new(Vec::new()),
            cover_fetches: AtomicUsize::new(0),
            favorite_writes: Mutex::new(Vec::new()),
            track_fetches: AtomicUsize::new(0),
            track_batch_fetches: AtomicUsize::new(0),
            waveform_fetches: AtomicUsize::new(0),
            analysis: AtomicBool::new(true),
            signed_out: AtomicBool::new(false),
            fail_history: AtomicBool::new(false),
            rejected_history_tracks: Mutex::new(Vec::new()),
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

    fn find_track(&self, id: Id) -> Option<Track> {
        self.fixtures
            .album_details
            .iter()
            .flat_map(|d| &d.tracks)
            .chain(&self.fixtures.tracks)
            .find(|t| t.id == id)
            .cloned()
    }

    fn playlists(&self) -> Result<MutexGuard<'_, Vec<PlaylistDetail>>, CoreError> {
        self.playlists
            .lock()
            .map_err(|_| CoreError::Storage("fake playlists lock poisoned".to_owned()))
    }

    fn edit_playlist(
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
        if detail.playlist.revision != revision {
            return Err(CoreError::Conflict);
        }
        edit(detail);
        renumber(detail);
        detail.playlist.revision += 1;
        Ok(detail.clone())
    }

    fn entries_for(&self, tracks: &[Id]) -> Vec<PlaylistEntry> {
        tracks
            .iter()
            .map(|&track_id| PlaylistEntry {
                position: 0,
                track_id,
                track: self.find_track(track_id),
            })
            .collect()
    }
}

fn page<T>(server: &FakeServer, offset: Option<i64>, items: Vec<T>) -> Page<T> {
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

struct FakeGatewayFactory(Arc<FakeServer>);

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

#[async_trait]
impl ServerGateway for FakeGateway {
    async fn info(&self) -> Result<ServerInfo, CoreError> {
        Ok(ServerInfo {
            name: "claveso".to_owned(),
            version: "0.1.0".to_owned(),
            api_version: "v1".to_owned(),
            connect_protocol_version: 1,
            transcode_profiles: vec![TranscodeProfile {
                id: "opus-128".to_owned(),
                codec: "opus".to_owned(),
                container: "ogg".to_owned(),
                bitrate_kbps: 128,
            }],
            cover_sizes: vec![256, 512],
            connectors: Vec::new(),
            features: ServerFeatures {
                connect: true,
                transcoding: true,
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
        let (tx, _rx) = watch::channel(ConnectState {
            status: SdkConnectStatus::Connected,
            device_id: fixtures.device_id,
            session: fixtures.session.clone(),
            devices,
            invitations: Invitations::default(),
            clock_offset_ms: 0,
        });
        Ok(Box::new(FakeConnect {
            tx,
            clock: self.0.clock.lock().map_or_default(|clock| clock.clone()),
            commands: Arc::clone(&self.0.connect_commands),
        }))
    }

    async fn artists(&self, query: &ArtistListQuery) -> Result<Page<Artist>, CoreError> {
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

    async fn albums(&self, query: &ListQuery) -> Result<Page<Album>, CoreError> {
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

    async fn delete_playlist(&self, id: Id) -> Result<(), CoreError> {
        self.0.playlists()?.retain(|d| d.playlist.id != id);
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
        Ok(AudioSource {
            track_id,
            content_type: Some("audio/ogg; codecs=opus".to_owned()),
            content_length: None,
            start_ms,
            gain_linear: 1.0,
            reader: Box::new(EmptyReader),
        })
    }
}

struct EmptyReader;

impl AudioStreamReader for EmptyReader {
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
        Ok(None)
    }
}

struct FakeConnect {
    tx: watch::Sender<ConnectState>,
    clock: Clock,
    commands: Arc<Mutex<Vec<SessionCommand>>>,
}

fn apply_session_command(state: &mut ConnectState, command: SessionCommand, now_ms: i64) {
    state.session.seq += 1;
    let now = now_ms.saturating_add(state.clock_offset_ms);
    let index = state.session.playback.index();
    let position = state.session.playback.position_at(now).unwrap_or(0);
    match command {
        SessionCommand::PlayQueue {
            tracks,
            start_index,
        } => {
            state.session.queue = tracks;
            state.session.playback = Playback::Playing {
                index: start_index,
                position_ms: 0,
                anchored_at_ms: now,
            };
        }
        SessionCommand::TransferTo { device_id } => state.session.active_device = Some(device_id),
        SessionCommand::TrackEnded { index } => {
            state.session.playback = if index + 1 < state.session.queue.len() {
                Playback::Playing {
                    index: index + 1,
                    position_ms: 0,
                    anchored_at_ms: now,
                }
            } else {
                Playback::Stopped
            };
        }
        SessionCommand::Pause => {
            if let Some(index) = index {
                state.session.playback = Playback::Paused {
                    index,
                    position_ms: position,
                };
            }
        }
        SessionCommand::Resume => {
            if let Some(index) = index {
                state.session.playback = Playback::Playing {
                    index,
                    position_ms: position,
                    anchored_at_ms: now,
                };
            }
        }
        SessionCommand::Seek { position_ms } => {
            if let Some(index) = index {
                state.session.playback = Playback::Playing {
                    index,
                    position_ms,
                    anchored_at_ms: now,
                };
            }
        }
        SessionCommand::SetVolume { volume } => state.session.volume = volume.min(100),
        SessionCommand::SetShuffle { enabled } => {
            state.session.shuffle = enabled.then(|| (0..state.session.queue.len()).collect());
        }
        SessionCommand::SetRepeat { repeat } => state.session.repeat = repeat,
        _ => {}
    }
}

#[async_trait]
impl GatewayConnect for FakeConnect {
    fn state(&self) -> ConnectState {
        self.tx.borrow().clone()
    }

    fn subscribe(&self) -> watch::Receiver<ConnectState> {
        self.tx.subscribe()
    }

    async fn send(&self, command: SessionCommand) -> Result<(), CoreError> {
        if matches!(command, SessionCommand::PlayQueue { .. })
            && self.tx.borrow().session.active_device.is_none()
        {
            return Err(CoreError::Validation("no_active_device".to_owned()));
        }
        if let Ok(mut guard) = self.commands.lock() {
            guard.push(command.clone());
        }
        self.tx
            .send_modify(|state| apply_session_command(state, command, self.clock.now_ms()));
        Ok(())
    }
}

/// Audio backend that records loads, gain, and stops instead of producing sound.
#[derive(Default)]
pub struct FakeAudioBackend {
    sink: Mutex<Option<AudioEventSink>>,
    loaded: Mutex<Vec<Id>>,
    prefetched: Mutex<Vec<Id>>,
    source_gains: Mutex<Vec<(Id, f32)>>,
    adoptable: Mutex<Option<Id>>,
    adopted: Mutex<Vec<Id>>,
    gain_updates: Mutex<Vec<(Id, f32)>>,
    seeks: Mutex<Vec<(Id, u64)>>,
    stops: AtomicUsize,
    output_devices: Mutex<Vec<OutputDevice>>,
    selected_devices: Mutex<Vec<Option<String>>>,
}

impl FakeAudioBackend {
    /// Delivers `event` to the core as if the audio thread produced it; `TrackEnded` makes the last prefetch adoptable.
    pub fn emit(&self, event: AudioEvent) {
        if matches!(event, AudioEvent::TrackEnded { .. })
            && let Ok(mut adoptable) = self.adoptable.lock()
        {
            *adoptable = self.prefetched_tracks().last().copied();
        }
        if let Ok(guard) = self.sink.lock()
            && let Some(sink) = guard.as_ref()
        {
            sink(event);
        }
    }

    /// Track ids passed to `load`, in order.
    #[must_use]
    pub fn loaded_tracks(&self) -> Vec<Id> {
        self.loaded
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// Track ids passed to `prefetch`, in order.
    #[must_use]
    pub fn prefetched_tracks(&self) -> Vec<Id> {
        self.prefetched
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// `(track_id, gain_linear)` of every source passed to `load` or `prefetch`, in order.
    #[must_use]
    pub fn source_gains(&self) -> Vec<(Id, f32)> {
        self.source_gains
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// Track ids taken over through `adopt`, in order.
    #[must_use]
    pub fn adopted_tracks(&self) -> Vec<Id> {
        self.adopted
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// `(track_id, gain)` of every `set_gain_linear` call, in order.
    #[must_use]
    pub fn gain_updates(&self) -> Vec<(Id, f32)> {
        self.gain_updates
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// `(track_id, position_ms)` of every `seek` call, in order.
    #[must_use]
    pub fn seeks(&self) -> Vec<(Id, u64)> {
        self.seeks.lock().map_or_else(|_| Vec::new(), |g| g.clone())
    }

    /// Number of `stop` calls.
    #[must_use]
    pub fn stop_count(&self) -> usize {
        self.stops.load(Ordering::SeqCst)
    }

    /// Sets the devices `output_devices` returns.
    pub fn set_output_devices(&self, devices: Vec<OutputDevice>) {
        if let Ok(mut guard) = self.output_devices.lock() {
            *guard = devices;
        }
    }

    /// Every `set_output_device` argument, in order.
    #[must_use]
    pub fn selected_devices(&self) -> Vec<Option<String>> {
        self.selected_devices
            .lock()
            .map_or_else(|_| Vec::new(), |g| g.clone())
    }
}

fn record<T>(slot: &Mutex<Vec<T>>, value: T) {
    if let Ok(mut guard) = slot.lock() {
        guard.push(value);
    }
}

impl AudioBackend for FakeAudioBackend {
    fn set_event_sink(&self, sink: AudioEventSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        record(&self.loaded, source.track_id);
        record(&self.source_gains, (source.track_id, source.gain_linear));
        Ok(())
    }

    fn adopt(&self, track_id: Id) -> bool {
        let adopted = self
            .adoptable
            .lock()
            .is_ok_and(|mut slot| slot.take_if(|id| *id == track_id).is_some());
        if adopted {
            record(&self.adopted, track_id);
        }
        adopted
    }

    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError> {
        record(&self.prefetched, source.track_id);
        record(&self.source_gains, (source.track_id, source.gain_linear));
        Ok(())
    }

    fn pause(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn resume(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn seek(&self, track_id: Id, position_ms: u64) -> Result<(), CoreError> {
        record(&self.seeks, (track_id, position_ms));
        Ok(())
    }

    fn set_volume(&self, _volume: u8) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError> {
        record(&self.gain_updates, (track_id, gain));
        Ok(())
    }

    fn stop(&self) -> Result<(), CoreError> {
        self.stops.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn output_devices(&self) -> Result<Vec<OutputDevice>, CoreError> {
        self.output_devices
            .lock()
            .map(|g| g.clone())
            .map_err(|_| CoreError::Audio("fake device list poisoned".to_owned()))
    }

    fn set_output_device(&self, device: Option<String>) -> Result<(), CoreError> {
        record(&self.selected_devices, device);
        Ok(())
    }
}

/// OS media controls stand-in that lets tests press media keys.
#[derive(Default)]
pub struct FakeMediaControls {
    sink: Mutex<Option<MediaCommandSink>>,
    updates: AtomicUsize,
}

impl FakeMediaControls {
    /// Number of `set_playback` calls.
    #[must_use]
    pub fn update_count(&self) -> usize {
        self.updates.load(Ordering::SeqCst)
    }

    /// Delivers `command` to the core as if the OS sent it.
    pub fn emit(&self, command: MediaCommand) {
        if let Ok(guard) = self.sink.lock()
            && let Some(sink) = guard.as_ref()
        {
            sink(command);
        }
    }
}

impl MediaControls for FakeMediaControls {
    fn set_command_sink(&self, sink: MediaCommandSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn set_metadata(&self, _metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_playback(&self, _state: MediaPlaybackState) -> Result<(), CoreError> {
        self.updates.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
