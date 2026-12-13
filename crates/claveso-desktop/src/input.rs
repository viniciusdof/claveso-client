use claveso_core::Command;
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
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::TogglePlay => "Play / Pause",
            Self::Previous => "Previous track",
            Self::Next => "Next track",
            Self::SeekBack => "Seek back",
            Self::SeekForward => "Seek forward",
            Self::VolumeDown => "Volume down",
            Self::VolumeUp => "Volume up",
            Self::Shuffle => "Toggle shuffle",
            Self::Repeat => "Cycle repeat (Off → All → One)",
            Self::Popover(Popover::Lyrics) => "Lyrics",
            Self::Popover(Popover::Queue) => "Queue",
            Self::Popover(Popover::Devices) => "Connect devices",
            Self::Popover(Popover::Volume) => "Volume",
            Self::Popover(Popover::Profile) => "Profile & servers",
            Self::Search => "Search",
            Self::Go(Route::Home) => "Go to Home",
            Self::Go(Route::Albums) => "Go to Albums",
            Self::Go(Route::Tracks) => "Go to Tracks",
            Self::Go(Route::Artists) => "Go to Artists",
            Self::Go(Route::Playlists) => "Go to Playlists",
            Self::Go(Route::Favorites) => "Go to Favorites",
            Self::Go(Route::History) => "Go to History",
            Self::Go(_) => "Go to Settings",
            Self::NewPlaylist => "New playlist",
            Self::Theme => "Toggle dark / light theme",
            Self::Help => "Keyboard shortcuts",
        }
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
