pub(crate) mod album;
pub(crate) mod artist;
pub(crate) mod favorites;
pub(crate) mod home;
pub(crate) mod library;
pub(crate) mod playlist;
pub(crate) mod search;
pub(crate) mod settings;
pub(crate) mod song;
pub(crate) mod tracks;

use claveso_core::Command;
use claveso_core::i18n::Locale;
use claveso_core::protocol::{FavoriteKind, Id};
use opentui::prelude::SelectOption;

use crate::state::{AppState, Modal, RelatedSection, Route};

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
    LoadMoreSearch,
    ConfirmDelete,
    SelectGenre(Option<String>),
    CloseOverlay,
    Smart(crate::state::SmartAction),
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

/// What the `s` shortcut favorites for the highlighted row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FavoriteTarget {
    pub(crate) kind: FavoriteKind,
    pub(crate) id: Id,
    pub(crate) favorite: bool,
}

/// One selectable line plus the context row-scoped shortcuts (`a`, `e`, `i`, `r`, `d`, `s`, `K`/`J`) act on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub(crate) label: String,
    pub(crate) desc: String,
    pub(crate) action: Action,
    pub(crate) track: Option<Id>,
    pub(crate) entry: Option<PlaylistSlot>,
    pub(crate) playlist: Option<Id>,
    pub(crate) queue_index: Option<usize>,
    pub(crate) favorite: Option<FavoriteTarget>,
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
            favorite: None,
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

    pub(crate) const fn favorite(mut self, kind: FavoriteKind, id: Id, favorite: bool) -> Self {
        self.favorite = Some(FavoriteTarget { kind, id, favorite });
        self
    }

    pub(crate) fn option(&self) -> SelectOption {
        let label = match self.favorite {
            Some(target) if target.favorite => format!("★ {}", self.label),
            _ => self.label.clone(),
        };
        SelectOption::new(label, self.desc.clone())
    }
}

/// Tab strip labels and the selected index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tabs {
    pub(crate) labels: Vec<String>,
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

    pub(crate) fn loading(l: Locale, title: &str) -> Self {
        Self::new(
            title,
            l.t("common.loading")
                .arg("what", title.to_lowercase())
                .to_string(),
        )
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
        Route::Tracks => tracks::view(state),
        Route::Favorites => favorites::view(state),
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

pub(crate) fn related_status_key<T>(section: &RelatedSection<T>) -> Option<&'static str> {
    if section.items.is_empty() {
        if !section.loaded {
            Some("common.related_loading")
        } else if section.pending {
            Some("common.related_pending")
        } else {
            Some("common.related_empty")
        }
    } else {
        None
    }
}
