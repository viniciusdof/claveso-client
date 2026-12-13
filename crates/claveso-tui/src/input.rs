use claveso_core::Command;
use opentui::prelude::KeyEvent;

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
    Quit,
    FocusNext,
    FocusSidebar,
    FocusMain,
    Back,
    PrevTab,
    NextTab,
    AddToPlaylist,
    Enqueue,
    TrackInfo,
    Rename,
    Delete,
    MoveUp,
    MoveDown,
    Filter,
    Favorite,
    FavoritesOnly,
    Sort,
    LibraryFilters,
    Genres,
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
            Self::Go(Route::Artists) => "Go to Artists",
            Self::Go(Route::Playlists) => "Go to Playlists",
            Self::Go(Route::History) => "Go to History",
            Self::Go(Route::Tracks) => "Go to Tracks",
            Self::Go(Route::Favorites) => "Go to Favorites",
            Self::Go(_) => "Go to Settings",
            Self::NewPlaylist => "New playlist",
            Self::Theme => "Toggle dark / light theme",
            Self::Help => "Keyboard shortcuts",
            Self::Quit => "Quit",
            Self::FocusNext => "Switch focus Sidebar ↔ Main",
            Self::FocusSidebar => "Focus sidebar",
            Self::FocusMain => "Focus main pane",
            Self::Back => "Go back",
            Self::PrevTab => "Previous tab",
            Self::NextTab => "Next tab",
            Self::AddToPlaylist => "Add selected track to playlist",
            Self::Enqueue => "Add selected track to queue",
            Self::TrackInfo => "Lyrics & credits of selected track",
            Self::Rename => "Rename playlist",
            Self::Delete => "Delete playlist / remove entry",
            Self::MoveUp => "Move playlist entry up",
            Self::MoveDown => "Move playlist entry down",
            Self::Filter => "Filter album tracks",
            Self::LibraryFilters => "Filter library (genre/year/compilation)",
            Self::Genres => "Pick a genre",
            Self::Favorite => "Favorite / unfavorite selection",
            Self::FavoritesOnly => "Show favorites only in Albums and Artists",
            Self::Sort => "Cycle album sort (Title → Artist → Date → Added)",
        }
    }
}

pub(crate) struct Binding {
    pub(crate) keys: &'static [&'static str],
    pub(crate) display: &'static str,
    pub(crate) action: KeyAction,
}

const fn bind(keys: &'static [&'static str], display: &'static str, action: KeyAction) -> Binding {
    Binding {
        keys,
        display,
        action,
    }
}

/// Global shortcuts; `claveso-desktop` binds the same keys to the same actions.
pub(crate) const KEYMAP: &[Binding] = &[
    bind(&["space"], "Space", KeyAction::TogglePlay),
    bind(&["["], "[", KeyAction::Previous),
    bind(&["]"], "]", KeyAction::Next),
    bind(&[","], ",", KeyAction::SeekBack),
    bind(&["."], ".", KeyAction::SeekForward),
    bind(&["-"], "-", KeyAction::VolumeDown),
    bind(&["="], "=", KeyAction::VolumeUp),
    bind(&["z"], "z", KeyAction::Shuffle),
    bind(&["x"], "x", KeyAction::Repeat),
    bind(&["shift+l"], "L", KeyAction::Popover(Popover::Lyrics)),
    bind(&["shift+q"], "Q", KeyAction::Popover(Popover::Queue)),
    bind(&["shift+d"], "D", KeyAction::Popover(Popover::Devices)),
    bind(&["shift+v"], "V", KeyAction::Popover(Popover::Volume)),
    bind(&["shift+p"], "P", KeyAction::Popover(Popover::Profile)),
    bind(&["/"], "/", KeyAction::Search),
    bind(&["1"], "1", KeyAction::Go(Route::Home)),
    bind(&["2"], "2", KeyAction::Go(Route::Albums)),
    bind(&["3"], "3", KeyAction::Go(Route::Artists)),
    bind(&["4"], "4", KeyAction::Go(Route::Playlists)),
    bind(&["5"], "5", KeyAction::Go(Route::History)),
    bind(&["6"], "6", KeyAction::Go(Route::Settings)),
    bind(&["7"], "7", KeyAction::Go(Route::Tracks)),
    bind(&["8"], "8", KeyAction::Go(Route::Favorites)),
    bind(&["n"], "n", KeyAction::NewPlaylist),
    bind(&["t"], "t", KeyAction::Theme),
    bind(&["?"], "?", KeyAction::Help),
];

/// Terminal-only keys standing in for the mouse buttons of `claveso-desktop`.
pub(crate) const TERMINAL_KEYMAP: &[Binding] = &[
    bind(&["q"], "q", KeyAction::Quit),
    bind(&["tab"], "Tab", KeyAction::FocusNext),
    bind(&["h", "left"], "h / ←", KeyAction::FocusSidebar),
    bind(&["l", "right"], "l / →", KeyAction::FocusMain),
    bind(&["backspace", "escape"], "Backspace", KeyAction::Back),
    bind(&["{", "shift+tab"], "{ / Shift+Tab", KeyAction::PrevTab),
    bind(&["}"], "}", KeyAction::NextTab),
    bind(&["a"], "a", KeyAction::AddToPlaylist),
    bind(&["e"], "e", KeyAction::Enqueue),
    bind(&["i"], "i", KeyAction::TrackInfo),
    bind(&["r"], "r", KeyAction::Rename),
    bind(&["d"], "d", KeyAction::Delete),
    bind(&["shift+k"], "K", KeyAction::MoveUp),
    bind(&["shift+j"], "J", KeyAction::MoveDown),
    bind(&["f"], "f", KeyAction::Filter),
    bind(&["s"], "s", KeyAction::Favorite),
    bind(&["shift+s"], "S", KeyAction::FavoritesOnly),
    bind(&["shift+o"], "O", KeyAction::Sort),
    bind(&["shift+f"], "F", KeyAction::LibraryFilters),
    bind(&["g"], "g", KeyAction::Genres),
];

pub(crate) fn lookup(map: &[Binding], key: &KeyEvent) -> Option<KeyAction> {
    map.iter()
        .find(|binding| binding.keys.iter().any(|k| key.matches(*k)))
        .map(|binding| binding.action)
}

/// Runs a global action; returns `false` for terminal-only actions the caller must handle.
pub(crate) fn run_global(state: &mut AppState, action: KeyAction) -> bool {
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
        KeyAction::Go(route) => state.navigate(route),
        KeyAction::NewPlaylist => state.start_new_playlist(Vec::new()),
        KeyAction::Theme => state.dispatch(Command::ToggleTheme),
        KeyAction::Help => state.toggle_modal(Modal::Help),
        _ => return false,
    }
    true
}
