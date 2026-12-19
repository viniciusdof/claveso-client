use std::path::PathBuf;
use std::sync::Arc;

use claveso_core::protocol::{
    Album, Artist, ArtistDetail, ConnectDevice, Credit, Favorite, HistoryEntry, HistoryKind, Id,
    Role, SearchResults, Track, Waveform,
};
use claveso_core::testing::{
    FakeServer, Fixtures, album, album_detail, artist, artist_ref, device, playlist, synced_lyrics,
    temp_root, track,
};
use claveso_core::{
    AudioBackend, ClientFlavor, Core, CoreConfig, CoreError, CoreHandle, InMemorySecretStore,
    NoopAudioBackend, PlatformAdapters,
};

pub(crate) fn start_fake_core(
    server: &Arc<FakeServer>,
) -> Result<(CoreHandle, PathBuf), CoreError> {
    start_fake_core_with_audio(server, Arc::new(NoopAudioBackend))
}

pub(crate) fn start_fake_core_with_audio(
    server: &Arc<FakeServer>,
    audio: Arc<dyn AudioBackend>,
) -> Result<(CoreHandle, PathBuf), CoreError> {
    let root = temp_root("desktop-fake");
    let config = CoreConfig::builder(ClientFlavor::Desktop, root.join("data"), root.join("cache"))
        .player_mode(true)
        .build()?;
    let adapters = PlatformAdapters::builder(Arc::new(InMemorySecretStore::default()))
        .audio(audio)
        .gateway_factory(server.factory())
        .build();
    let core = Core::start_in_memory(config, adapters)?;
    Ok((core, root))
}

pub(crate) fn fixtures() -> Fixtures {
    let daft_punk = artist_ref(10, "Daft Punk");
    let ram = Album {
        release_date: Some("2013".to_owned()),
        ..album(55, "Random Access Memories", &daft_punk)
    };
    let instant_crush = Track {
        credits: vec![Credit {
            artist: artist_ref(11, "Julian Casablancas"),
            role: Role::Producer,
            instrument: Some("Lead Guitar".to_owned()),
        }],
        track_number: Some(5),
        duration_ms: 337_000,
        bitrate_kbps: Some(2_840),
        sample_rate_hz: Some(88_200),
        bit_depth: Some(24),
        genres: vec!["Electronic".to_owned(), "Synth-Pop".to_owned()],
        has_lyrics: true,
        ..track(101, "Instant Crush", &ram)
    };
    let ram = album_detail(ram, vec![instant_crush.clone()]);
    let embedded = track(777, "Embedded Only", &ram.album);
    let aerodynamic = track(888, "Aerodynamic", &ram.album);
    let digital_love = Track {
        genres: vec!["Electronic".to_owned()],
        ..track(889, "Digital Love", &ram.album)
    };
    let favorites = vec![
        Favorite::Track {
            track: Track {
                favorite: true,
                ..instant_crush.clone()
            },
        },
        Favorite::Album {
            album: Album {
                favorite: true,
                ..ram.album.clone()
            },
        },
        Favorite::Artist {
            artist: Artist {
                favorite: true,
                ..artist(10, "Daft Punk")
            },
        },
    ];
    Fixtures {
        username: "vinicius".to_owned(),
        devices: vec![
            device(77, "MacBook (Desktop)", true),
            ConnectDevice {
                shared: true,
                ..device(88, "Living Room Speaker", true)
            },
        ],
        artists: vec![artist(10, "Daft Punk")],
        artist_details: vec![ArtistDetail {
            artist: artist(10, "Daft Punk"),
            albums: vec![ram.album.clone()],
            bio: Some("French electronic music duo.".to_owned()),
            url: None,
        }],
        albums: vec![ram.album.clone()],
        search: SearchResults {
            artists: Vec::new(),
            albums: vec![ram.album.clone()],
            tracks: vec![instant_crush.clone()],
        },
        album_details: vec![ram],
        lyrics: [(
            Id::from(101),
            synced_lyrics(&[
                (0, "And we will never be alone again"),
                (10_000, "'Cause it doesn't happen every day"),
            ]),
        )]
        .into(),
        waveforms: [(
            Id::from(101),
            Waveform {
                peaks: (0..1000)
                    .map(|index| u8::try_from(index % 256).unwrap_or(0))
                    .collect(),
            },
        )]
        .into(),
        playlists: vec![playlist(300, "Late Night Vinyl", &[instant_crush])],
        tracks: vec![aerodynamic, digital_love],
        favorites,
        history: vec![HistoryEntry {
            track_id: Some(Id::from(777)),
            track: Some(embedded),
            device_id: Some(Id::from(77)),
            kind: HistoryKind::Play,
            started_at: 1_700_000_000_000,
            listened_ms: 240_000,
        }],
        ..Fixtures::default()
    }
}
