use std::path::PathBuf;
use std::sync::Arc;

use claveso_core::protocol::{
    Album, ArtistDetail, ConnectDevice, Favorite, Id, SearchResults, Track, Waveform,
};
use claveso_core::testing::{
    FakeServer, Fixtures, album, album_detail, artist, artist_ref, device, playlist, synced_lyrics,
    temp_root, track,
};
use claveso_core::{
    ClientFlavor, Core, CoreConfig, CoreError, CoreHandle, InMemorySecretStore, PlatformAdapters,
    WakeupCallback,
};

pub(crate) fn start_fake_core(
    server: &Arc<FakeServer>,
    remote_mode: bool,
    wakeup: WakeupCallback,
) -> Result<(CoreHandle, PathBuf), CoreError> {
    let root = temp_root("tui-test");
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .player_mode(!remote_mode)
        .build()?;
    let adapters = PlatformAdapters::builder(Arc::new(InMemorySecretStore::default()))
        .gateway_factory(server.factory())
        .on_wake(wakeup)
        .build();
    let core = Core::start_in_memory(config, adapters)?;
    Ok((core, root))
}

pub(crate) fn fixtures() -> Fixtures {
    let daft_punk = artist_ref(10, "Daft Punk");
    let discovery = Album {
        release_date: Some("2001".to_owned()),
        has_cover: false,
        ..album(55, "Discovery", &daft_punk)
    };
    let homework = Album {
        release_date: Some("1997".to_owned()),
        has_cover: false,
        ..album(56, "Homework", &daft_punk)
    };
    let get_lucky = Track {
        genres: vec!["Electronic".to_owned()],
        has_lyrics: true,
        favorite: true,
        ..track(101, "Get Lucky", &discovery)
    };
    let instant_crush = Track {
        genres: vec!["Electronic".to_owned()],
        track_number: Some(2),
        ..track(102, "Instant Crush", &discovery)
    };
    let around_the_world = Track {
        genres: vec!["House".to_owned()],
        duration_ms: 429_000,
        ..track(103, "Around the World", &homework)
    };
    let discovery = album_detail(discovery, vec![get_lucky.clone(), instant_crush]);
    let favorite_album = discovery.album.clone();
    let homework = album_detail(homework, vec![around_the_world]);
    Fixtures {
        username: "vinicius".to_owned(),
        devices: vec![
            device(77, "MacBook (TUI)", true),
            ConnectDevice {
                shared: true,
                ..device(88, "Living Room Speaker", true)
            },
        ],
        artists: vec![artist(10, "Daft Punk")],
        artist_details: vec![ArtistDetail {
            artist: artist(10, "Daft Punk"),
            albums: vec![discovery.album.clone()],
            bio: Some("French electronic duo.".to_owned()),
            url: None,
        }],
        albums: vec![discovery.album.clone(), homework.album.clone()],
        search: SearchResults {
            artists: Vec::new(),
            albums: vec![discovery.album.clone()],
            tracks: vec![get_lucky.clone()],
        },
        album_details: vec![discovery, homework],
        lyrics: [(
            Id::from(101),
            synced_lyrics(&[(0, "We're up all night"), (10_000, "To get lucky")]),
        )]
        .into(),
        waveforms: [(
            Id::from(101),
            Waveform {
                peaks: (0..1000)
                    .map(|index| u8::try_from((index * 7) % 256).unwrap_or(0))
                    .collect(),
            },
        )]
        .into(),
        cover: None,
        favorites: vec![
            Favorite::Track {
                track: get_lucky.clone(),
            },
            Favorite::Album {
                album: favorite_album,
            },
            Favorite::Artist {
                artist: artist(10, "Daft Punk"),
            },
        ],
        playlists: vec![playlist(300, "Favorites", &[get_lucky])],
        ..Fixtures::default()
    }
}
