use claveso_core::OutputKind;
use phosphor_svgs::style::{fill, regular};
use rune::Icon;

pub(crate) static HOME: Icon = Icon::svg("ph-house", regular::HOUSE);
pub(crate) static SEARCH: Icon = Icon::svg("ph-magnifying-glass", regular::MAGNIFYING_GLASS);
pub(crate) static BACK: Icon = Icon::svg("ph-caret-left", regular::CARET_LEFT);
pub(crate) static LIBRARY: Icon = Icon::svg("ph-books", regular::BOOKS);
pub(crate) static PLAYLISTS: Icon = Icon::svg("ph-playlist", regular::PLAYLIST);
pub(crate) static ALBUMS: Icon = Icon::svg("ph-vinyl-record", regular::VINYL_RECORD);
pub(crate) static ARTISTS: Icon = Icon::svg("ph-users", regular::USERS);
pub(crate) static TRACKS: Icon = Icon::svg("ph-music-notes", regular::MUSIC_NOTES);
pub(crate) static FAVORITES: Icon = Icon::svg("ph-star", regular::STAR);
pub(crate) static HISTORY: Icon = Icon::svg(
    "ph-clock-counter-clockwise",
    regular::CLOCK_COUNTER_CLOCKWISE,
);
pub(crate) static CARET_DOWN: Icon = Icon::svg("ph-caret-down", regular::CARET_DOWN);
pub(crate) static CARET_RIGHT: Icon = Icon::svg("ph-caret-right", regular::CARET_RIGHT);
pub(crate) static SUN: Icon = Icon::svg("ph-sun", regular::SUN);
pub(crate) static MOON: Icon = Icon::svg("ph-moon", regular::MOON);
pub(crate) static GEAR: Icon = Icon::svg("ph-gear-six", regular::GEAR_SIX);
pub(crate) static EXTERNAL_LINK: Icon = Icon::svg("ph-arrow-square-out", regular::ARROW_SQUARE_OUT);
pub(crate) static BROADCAST: Icon = Icon::svg("ph-broadcast", regular::BROADCAST);

pub(crate) static PLAY: Icon = Icon::svg("ph-play-fill", fill::PLAY);
pub(crate) static PAUSE: Icon = Icon::svg("ph-pause-fill", fill::PAUSE);
pub(crate) static SKIP_BACK: Icon = Icon::svg("ph-skip-back-fill", fill::SKIP_BACK);
pub(crate) static SKIP_FORWARD: Icon = Icon::svg("ph-skip-forward-fill", fill::SKIP_FORWARD);
pub(crate) static SHUFFLE: Icon = Icon::svg("ph-shuffle", regular::SHUFFLE);
pub(crate) static REPEAT: Icon = Icon::svg("ph-repeat", regular::REPEAT);
pub(crate) static REPEAT_ONCE: Icon = Icon::svg("ph-repeat-once", regular::REPEAT_ONCE);
pub(crate) static LYRICS: Icon = Icon::svg("ph-microphone-stage", regular::MICROPHONE_STAGE);
pub(crate) static QUEUE: Icon = Icon::svg("ph-queue", regular::QUEUE);
pub(crate) static DEVICES: Icon = Icon::svg("ph-devices", regular::DEVICES);
pub(crate) static PLUS: Icon = Icon::svg("ph-plus", regular::PLUS);
pub(crate) static CLOSE: Icon = Icon::svg("ph-x", regular::X);
pub(crate) static SIGN_OUT: Icon = Icon::svg("ph-sign-out", regular::SIGN_OUT);
pub(crate) static USER_PLUS: Icon = Icon::svg("ph-user-plus", regular::USER_PLUS);
pub(crate) static CHECK: Icon = Icon::svg("ph-check", regular::CHECK);
pub(crate) static INFO: Icon = Icon::svg("ph-info", regular::INFO);
pub(crate) static LIST_PLUS: Icon = Icon::svg("ph-list-plus", regular::LIST_PLUS);
pub(crate) static TRASH: Icon = Icon::svg("ph-trash", regular::TRASH);
pub(crate) static VOLUME: Icon = Icon::svg("ph-speaker-high", regular::SPEAKER_HIGH);
pub(crate) static VOLUME_MUTE: Icon = Icon::svg("ph-speaker-slash", regular::SPEAKER_SLASH);
pub(crate) static ARROW_UP: Icon = Icon::svg("ph-arrow-up", regular::ARROW_UP);
pub(crate) static ARROW_DOWN: Icon = Icon::svg("ph-arrow-down", regular::ARROW_DOWN);
pub(crate) static PENCIL: Icon = Icon::svg("ph-pencil-simple", regular::PENCIL_SIMPLE);
pub(crate) static KEYBOARD: Icon = Icon::svg("ph-keyboard", regular::KEYBOARD);
pub(crate) static STAR: Icon = Icon::svg("ph-star", regular::STAR);
pub(crate) static STAR_FILLED: Icon = Icon::svg("ph-star-fill", fill::STAR);

pub(crate) static SPEAKERS: Icon = Icon::svg("ph-speaker-hifi", regular::SPEAKER_HIFI);
pub(crate) static HEADPHONES: Icon = Icon::svg("ph-headphones", regular::HEADPHONES);
pub(crate) static BLUETOOTH: Icon = Icon::svg("ph-bluetooth", regular::BLUETOOTH);
pub(crate) static DISPLAY: Icon = Icon::svg("ph-monitor", regular::MONITOR);
pub(crate) static USB: Icon = Icon::svg("ph-usb", regular::USB);
pub(crate) static NETWORK: Icon = Icon::svg("ph-wifi-high", regular::WIFI_HIGH);
pub(crate) static VIRTUAL: Icon = Icon::svg("ph-waveform", regular::WAVEFORM);
pub(crate) static OUTPUT: Icon = Icon::svg("ph-speaker-simple-high", regular::SPEAKER_SIMPLE_HIGH);
pub(crate) static LAPTOP: Icon = Icon::svg("ph-laptop", regular::LAPTOP);

pub(crate) const fn output_kind(kind: OutputKind) -> &'static Icon {
    match kind {
        OutputKind::Speakers => &SPEAKERS,
        OutputKind::Headphones => &HEADPHONES,
        OutputKind::Bluetooth => &BLUETOOTH,
        OutputKind::Display => &DISPLAY,
        OutputKind::Usb => &USB,
        OutputKind::Network => &NETWORK,
        OutputKind::Virtual => &VIRTUAL,
        OutputKind::Other => &OUTPUT,
    }
}
