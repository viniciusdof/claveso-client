use claveso_core::Command;
use claveso_core::i18n::Locale;
use rune::{Key, KeyEvent};

use crate::state::{AppState, Modal, Popover, Route};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    TogglePlay,
    Previous,
    Next,
    SeekBack,
    SeekForward,
    VolumeDown,
    VolumeUp,
    Shuffle,
    Repeat,
    Popover(Popover),
    Search,
    Go(Route),
    NewPlaylist,
    Theme,
    Help,
}

impl KeyAction {
    pub(crate) fn label(self, l: Locale) -> String {
        let label = match self {
            Self::TogglePlay => l.t("common.keys.toggle_play"),
            Self::Previous => l.t("common.keys.previous"),
            Self::Next => l.t("common.keys.next"),
            Self::SeekBack => l.t("common.keys.seek_back"),
            Self::SeekForward => l.t("common.keys.seek_forward"),
            Self::VolumeDown => l.t("common.keys.volume_down"),
            Self::VolumeUp => l.t("common.keys.volume_up"),
            Self::Shuffle => l.t("common.keys.shuffle"),
            Self::Repeat => l.t("common.keys.repeat"),
            Self::Popover(Popover::Lyrics) => l.t("common.keys.lyrics"),
            Self::Popover(Popover::Queue) => l.t("common.keys.queue"),
            Self::Popover(Popover::Devices) => l.t("common.keys.devices"),
            Self::Popover(Popover::Volume) => l.t("common.keys.volume"),
            Self::Popover(Popover::Profile) => l.t("common.keys.profile"),
            Self::Search => l.t("common.keys.search"),
            Self::Go(Route::Home) => l.t("common.keys.go_home"),
            Self::Go(Route::Albums) => l.t("common.keys.go_albums"),
            Self::Go(Route::Tracks) => l.t("common.keys.go_tracks"),
            Self::Go(Route::Artists) => l.t("common.keys.go_artists"),
            Self::Go(Route::Playlists) => l.t("common.keys.go_playlists"),
            Self::Go(Route::Favorites) => l.t("common.keys.go_favorites"),
            Self::Go(Route::History) => l.t("common.keys.go_history"),
            Self::Go(_) => l.t("common.keys.go_settings"),
            Self::NewPlaylist => l.t("common.keys.new_playlist"),
            Self::Theme => l.t("common.keys.theme"),
            Self::Help => l.t("common.keys.help"),
        };
        label.into()
    }
}

/// Global shortcuts; `claveso-tui` binds the same keys to the same actions.
pub(crate) const KEYMAP: &[(&str, KeyAction)] = &[
    (" ", KeyAction::TogglePlay),
    ("[", KeyAction::Previous),
    ("]", KeyAction::Next),
    (",", KeyAction::SeekBack),
    (".", KeyAction::SeekForward),
    ("-", KeyAction::VolumeDown),
    ("=", KeyAction::VolumeUp),
    ("z", KeyAction::Shuffle),
    ("x", KeyAction::Repeat),
    ("L", KeyAction::Popover(Popover::Lyrics)),
    ("Q", KeyAction::Popover(Popover::Queue)),
    ("D", KeyAction::Popover(Popover::Devices)),
    ("V", KeyAction::Popover(Popover::Volume)),
    ("P", KeyAction::Popover(Popover::Profile)),
    ("/", KeyAction::Search),
    ("1", KeyAction::Go(Route::Home)),
    ("2", KeyAction::Go(Route::Albums)),
    ("3", KeyAction::Go(Route::Artists)),
    ("4", KeyAction::Go(Route::Playlists)),
    ("5", KeyAction::Go(Route::History)),
    ("6", KeyAction::Go(Route::Settings)),
    ("7", KeyAction::Go(Route::Tracks)),
    ("8", KeyAction::Go(Route::Favorites)),
    ("n", KeyAction::NewPlaylist),
    ("t", KeyAction::Theme),
    ("?", KeyAction::Help),
];

pub(crate) fn key_label(key: &str) -> &str {
    if key == " " { "Space" } else { key }
}

pub(crate) fn handle_key(state: &mut AppState, event: &KeyEvent) -> bool {
    match &event.key {
        Key::Escape => close_or_back(state),
        Key::Text(ch) => match KEYMAP.iter().find(|(key, _)| *key == ch.as_str()) {
            Some(&(_, action)) => {
                run(state, action);
                true
            }
            None => false,
        },
        _ => false,
    }
}

fn close_or_back(state: &mut AppState) -> bool {
    if state.modal.is_some() {
        state.modal = None;
    } else if state.popover.is_some() {
        state.popover = None;
    } else if !state.history_stack.is_empty() {
        state.navigate_back();
    } else {
        return false;
    }
    true
}

pub(crate) fn run(state: &mut AppState, action: KeyAction) {
    match action {
        KeyAction::TogglePlay => state.dispatch(Command::TogglePlayPause),
        KeyAction::Previous => state.dispatch(Command::Previous),
        KeyAction::Next => state.dispatch(Command::Next),
        KeyAction::SeekBack => {
            let delta_ms = -state.snapshot.ui.seek_step_ms;
            state.dispatch(Command::SeekBy { delta_ms });
        }
        KeyAction::SeekForward => {
            let delta_ms = state.snapshot.ui.seek_step_ms;
            state.dispatch(Command::SeekBy { delta_ms });
        }
        KeyAction::VolumeDown => {
            let delta = -state.snapshot.ui.volume_step;
            state.dispatch(Command::AdjustVolume { delta });
        }
        KeyAction::VolumeUp => {
            let delta = state.snapshot.ui.volume_step;
            state.dispatch(Command::AdjustVolume { delta });
        }
        KeyAction::Shuffle => state.dispatch(Command::ToggleShuffle),
        KeyAction::Repeat => state.dispatch(Command::CycleRepeat),
        KeyAction::Popover(target) => state.toggle_popover(target),
        KeyAction::Search | KeyAction::Go(Route::Search) => state.navigate(Route::Search),
        KeyAction::Go(route) => state.navigate(route),
        KeyAction::NewPlaylist => state.start_new_playlist(Vec::new()),
        KeyAction::Theme => state.toggle_theme(),
        KeyAction::Help => state.toggle_modal(Modal::Help),
    }
}
