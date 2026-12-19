use claveso_core::Command;
use claveso_core::i18n::Locale;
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
            Self::Go(Route::Artists) => l.t("common.keys.go_artists"),
            Self::Go(Route::Playlists) => l.t("common.keys.go_playlists"),
            Self::Go(Route::History) => l.t("common.keys.go_history"),
            Self::Go(Route::Tracks) => l.t("common.keys.go_tracks"),
            Self::Go(Route::Favorites) => l.t("common.keys.go_favorites"),
            Self::Go(_) => l.t("common.keys.go_settings"),
            Self::NewPlaylist => l.t("common.keys.new_playlist"),
            Self::Theme => l.t("common.keys.theme"),
            Self::Help => l.t("common.keys.help"),
            Self::Quit => l.t("common.keys.quit"),
            Self::FocusNext => l.t("common.keys.focus_next"),
            Self::FocusSidebar => l.t("common.keys.focus_sidebar"),
            Self::FocusMain => l.t("common.keys.focus_main"),
            Self::Back => l.t("common.keys.back"),
            Self::PrevTab => l.t("common.keys.prev_tab"),
            Self::NextTab => l.t("common.keys.next_tab"),
            Self::AddToPlaylist => l.t("common.keys.add_to_playlist"),
            Self::Enqueue => l.t("common.keys.enqueue"),
            Self::TrackInfo => l.t("common.keys.track_info"),
            Self::Rename => l.t("common.keys.rename"),
            Self::Delete => l.t("common.keys.delete"),
            Self::MoveUp => l.t("common.keys.move_up"),
            Self::MoveDown => l.t("common.keys.move_down"),
            Self::Filter => l.t("common.keys.filter"),
            Self::LibraryFilters => l.t("common.keys.library_filters"),
            Self::Genres => l.t("common.keys.genres"),
            Self::Favorite => l.t("common.keys.favorite"),
            Self::FavoritesOnly => l.t("common.keys.favorites_only"),
            Self::Sort => l.t("common.keys.sort"),
        };
        label.into()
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
