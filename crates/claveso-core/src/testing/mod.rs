//! Offline fakes shared by the client test suites behind the `test-support` feature.

mod audio;
mod gateway;
mod server;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use claveso_sdk::protocol::{
    Album, AlbumDetail, AlbumRef, Artist, ArtistRef, ConnectDevice, DeviceStatus, Id, Lyrics,
    LyricsText, Playlist, PlaylistDetail, PlaylistEntry, SyncedLine, Track,
};
use uuid::Uuid;

pub use self::audio::{FakeAudioBackend, FakeMediaControls};
pub use self::server::{FakeServer, Fixtures};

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
        has_image: false,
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
            library_id: None,
            source_path: None,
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
