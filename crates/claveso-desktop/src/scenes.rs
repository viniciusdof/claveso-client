use std::time::{Duration, Instant};

use claveso_core::Command;
use claveso_core::protocol::Id;
use claveso_core::testing::FakeServer;
use rune::TextEdit;

use crate::fixtures::{fixtures, start_fake_core};
use crate::state::{AppState, Banner, Detail, Popover, Route};

const ALBUM: i64 = 55;
const TRACK: i64 = 101;

type Scene = (&'static str, fn(&mut AppState));

pub(crate) const SCENES: &[Scene] = &[
    ("signed-out", signed_out),
    ("home", home),
    ("album", album),
    ("add-to-playlist", add_to_playlist),
    ("song", song),
    ("lyrics", lyrics),
    ("queue", queue),
    ("volume", volume),
    ("search", search),
    ("settings", settings),
];

// Scenes run before the first frame with no runtime polling, so data has to be pumped by hand.
fn pump_until(s: &mut AppState, what: &str, mut ready: impl FnMut(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        s.poll_core();
        if ready(s) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    s.banner = Some(Banner::Error(format!("scene timed out waiting for {what}")));
}

fn signed_out(s: &mut AppState) {
    match start_fake_core(&FakeServer::new(fixtures())) {
        Ok((core, _)) => s.attach_core(core),
        Err(err) => s.banner = Some(Banner::Error(err.to_string())),
    }
}

fn home(s: &mut AppState) {
    signed_out(s);
    s.sign_in.user = TextEdit::new("vinicius");
    s.sign_in.pass = TextEdit::new("secret");
    s.submit_sign_in();
    pump_until(s, "library", |s| {
        s.modal.is_none()
            && !s.library.albums.is_empty()
            && !s.library.playlists.is_empty()
            && !s.library.artists.is_empty()
    });
}

fn album(s: &mut AppState) {
    home(s);
    s.navigate(Route::AlbumDetail(Id::from(ALBUM)));
    pump_until(s, "album", |s| matches!(s.library.detail, Detail::Album(_)));
    s.dispatch(Command::PlayAlbum {
        album_id: Id::from(ALBUM),
        start_index: 0,
    });
    pump_until(s, "playback", |s| s.snapshot.now_playing.track.is_some());
}

fn add_to_playlist(s: &mut AppState) {
    album(s);
    s.start_add_to_playlist(vec![Id::from(TRACK)]);
}

fn song(s: &mut AppState) {
    album(s);
    s.navigate(Route::SongDetail(Id::from(TRACK)));
    pump_until(s, "lyrics", |s| {
        s.library.track_lyrics.contains_key(&Id::from(TRACK))
    });
}

fn lyrics(s: &mut AppState) {
    album(s);
    s.toggle_popover(Popover::Lyrics);
    pump_until(s, "now playing lyrics", |s| {
        s.snapshot.now_playing.lyrics.is_some()
    });
}

fn queue(s: &mut AppState) {
    album(s);
    s.toggle_popover(Popover::Queue);
}

fn volume(s: &mut AppState) {
    album(s);
    s.toggle_popover(Popover::Volume);
}

fn search(s: &mut AppState) {
    home(s);
    s.search_input = TextEdit::new("daft");
    s.submit_search();
    pump_until(s, "search results", |s| s.library.search_results.is_some());
}

fn settings(s: &mut AppState) {
    home(s);
    s.navigate(Route::Settings);
}
