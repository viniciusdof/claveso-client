pub(crate) mod album;
pub(crate) mod artist;
pub(crate) mod home;
pub(crate) mod library;
pub(crate) mod playlist;
pub(crate) mod search;
pub(crate) mod settings;
pub(crate) mod song;

use claveso_core::Command;
use claveso_core::protocol::Id;
use opentui::prelude::SelectOption;

use crate::state::{AppState, Modal, Route};
use crate::theme::ThemeVariant;

/// What activating a row does; screens stay pure and `app::activate` performs it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Action {
    None,
    Go(Route),
    Commands(Vec<Command>),
    Modal(Modal),
    NewPlaylist,
    AddToPlaylist(Vec<Id>),
    AddPendingTo(Id),
    RenamePlaylist(Id),
    ConfirmDelete,
    CloseOverlay,
    Theme(ThemeVariant),
}

impl Action {
    pub(crate) fn command(cmd: Command) -> Self {
        Self::Commands(vec![cmd])
    }
}

/// Position of a row inside an editable playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlaylistSlot {
    pub(crate) playlist_id: Id,
    pub(crate) position: usize,
    pub(crate) len: usize,
}

/// One selectable line plus the context row-scoped shortcuts (`a`, `e`, `i`, `r`, `d`, `K`/`J`) act on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) label: String,
    pub(crate) desc: String,
    pub(crate) action: Action,
    pub(crate) track: Option<Id>,
    pub(crate) entry: Option<PlaylistSlot>,
    pub(crate) playlist: Option<Id>,
    pub(crate) queue_index: Option<usize>,
}

impl Row {
    pub(crate) fn new(label: impl Into<String>, desc: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            desc: desc.into(),
            action,
            track: None,
            entry: None,
            playlist: None,
            queue_index: None,
        }
    }

    pub(crate) const fn track(mut self, id: Id) -> Self {
        self.track = Some(id);
        self
    }

    pub(crate) const fn entry(mut self, slot: PlaylistSlot) -> Self {
        self.entry = Some(slot);
        self
    }

    pub(crate) const fn playlist(mut self, id: Id) -> Self {
        self.playlist = Some(id);
        self
    }

    pub(crate) const fn queue_index(mut self, index: usize) -> Self {
        self.queue_index = Some(index);
        self
    }

    pub(crate) fn option(&self) -> SelectOption {
        SelectOption::new(self.label.clone(), self.desc.clone())
    }
}

/// Tab strip labels and the selected index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tabs {
    pub(crate) labels: Vec<&'static str>,
    pub(crate) selected: usize,
}

/// Everything the main pane renders for the current route.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ScreenView {
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) tabs: Option<Tabs>,
    pub(crate) intro: Option<String>,
    pub(crate) rows: Vec<Row>,
    pub(crate) filterable: bool,
}

impl ScreenView {
    pub(crate) fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            tabs: None,
            intro: None,
            rows: Vec::new(),
            filterable: false,
        }
    }

    pub(crate) fn loading(title: &str) -> Self {
        Self::new(title, format!("Loading {}...", title.to_lowercase()))
    }
}

pub(crate) fn view(state: &AppState) -> ScreenView {
    match state.route {
        Route::Home => home::view(state),
        Route::Search => search::view(state),
        Route::Albums => library::albums(state),
        Route::Artists => library::artists(state),
        Route::Playlists => library::playlists(state),
        Route::History => library::history(state),
        Route::AlbumDetail(id) => album::view(state, id),
        Route::ArtistDetail(id) => artist::view(state, id),
        Route::PlaylistDetail(id) => playlist::view(state, id),
        Route::SongDetail(id) => song::view(state, id),
        Route::Settings => settings::view(state),
    }
}

pub(crate) fn play_track(id: Id) -> Action {
    Action::command(Command::PlayQueue {
        tracks: vec![id],
        start_index: 0,
    })
}

pub(crate) fn marker(active: bool) -> &'static str {
    if active { "●" } else { "○" }
}
