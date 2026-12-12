mod forms;
mod library;
mod nav;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use claveso_core::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, HistoryEntry, Id, Lyrics, Playback, Playlist,
    PlaylistDetail, SearchResults, Track,
};
use claveso_core::{AppSnapshot, Command, CoreHandle, EventSubscription, ProfileId, RequestId};

pub(crate) use self::forms::SignInForm;
pub(crate) use self::nav::{ArtistTab, HomeFilter, Route, SongTab};
use crate::theme::{Palette, ThemeVariant};

const BANNER_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Popover {
    Lyrics,
    Queue,
    Devices,
    Volume,
    Profile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modal {
    SignIn,
    NewPlaylist,
    AddToPlaylist,
    RenamePlaylist(Id),
    ConfirmDeletePlaylist(Id),
    Help,
}

/// Whichever floating layer is on top; modals win over popovers like in `claveso-desktop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overlay {
    Modal(Modal),
    Popover(Popover),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Banner {
    Info(String),
    Error(String),
}

#[derive(Debug, Clone, Default)]
pub(crate) enum Detail {
    #[default]
    None,
    Album(Box<AlbumDetail>),
    Artist(Box<ArtistDetail>),
    Playlist(Box<PlaylistDetail>),
}

/// Pane holding keyboard focus while no overlay is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Sidebar,
    Main,
    Search,
    Filter,
}

/// Server data for the active profile; replaced wholesale whenever the profile changes.
#[derive(Default)]
pub(crate) struct Library {
    pub(crate) albums: Vec<Album>,
    pub(crate) albums_total: i64,
    pub(crate) albums_cursor: i64,
    pub(crate) artists: Vec<Artist>,
    pub(crate) artists_total: i64,
    pub(crate) artists_cursor: i64,
    pub(crate) playlists: Vec<Playlist>,
    pub(crate) playlists_total: i64,
    pub(crate) playlists_cursor: i64,
    pub(crate) history: Vec<HistoryEntry>,
    pub(crate) history_total: i64,
    pub(crate) history_cursor: i64,
    pub(crate) search_results: Option<SearchResults>,
    pub(crate) detail: Detail,
    pub(crate) track_cache: HashMap<Id, Track>,
    pub(crate) track_lyrics: HashMap<Id, Option<Lyrics>>,
}

/// Latest request per single-slot view, so late replies to abandoned requests are dropped.
#[derive(Default)]
pub(crate) struct Pending {
    pub(crate) detail: Option<RequestId>,
    pub(crate) search: Option<RequestId>,
    pub(crate) sign_in: Option<RequestId>,
}

pub(crate) struct AppState {
    pub(crate) core: CoreHandle,
    pub(crate) events: EventSubscription,
    pub(crate) snapshot: Arc<AppSnapshot>,
    pub(crate) theme: ThemeVariant,
    pub(crate) remote_mode: bool,

    pub(crate) route: Route,
    pub(crate) history_stack: Vec<(Route, usize)>,
    pub(crate) selected: usize,
    pub(crate) home_filter: HomeFilter,
    pub(crate) song_tab: SongTab,
    pub(crate) artist_tab: ArtistTab,
    pub(crate) playlists_expanded: bool,
    pub(crate) popover: Option<Popover>,
    pub(crate) modal: Option<Modal>,
    pub(crate) banner: Option<(Banner, Instant)>,
    pub(crate) focus: Focus,
    pub(crate) scrub: Option<(u64, Instant)>,

    pub(crate) library: Library,
    pub(crate) pending: Pending,

    pub(crate) search_query: String,
    pub(crate) page_filter: String,
    pub(crate) pending_tracks: Vec<Id>,
    pub(crate) bootstrapped_profile: Option<ProfileId>,
}

impl AppState {
    pub(crate) fn new(core: CoreHandle, remote_mode: bool, theme: ThemeVariant) -> Self {
        Self {
            events: core.subscribe(),
            snapshot: core.snapshot(),
            core,
            theme,
            remote_mode,
            route: Route::Home,
            history_stack: Vec::new(),
            selected: 0,
            home_filter: HomeFilter::All,
            song_tab: SongTab::Lyrics,
            artist_tab: ArtistTab::Overview,
            playlists_expanded: true,
            popover: None,
            modal: None,
            banner: None,
            focus: Focus::Main,
            scrub: None,
            library: Library::default(),
            pending: Pending::default(),
            search_query: String::new(),
            page_filter: String::new(),
            pending_tracks: Vec::new(),
            bootstrapped_profile: None,
        }
    }

    pub(crate) fn dispatch(&self, cmd: Command) {
        self.request(cmd);
    }

    pub(crate) fn request(&self, cmd: Command) -> RequestId {
        self.core.dispatch(cmd)
    }

    pub(crate) const fn palette(&self) -> Palette {
        Palette::new(self.theme)
    }

    pub(crate) fn set_banner(&mut self, banner: Banner) {
        self.banner = Some((banner, Instant::now() + BANNER_TTL));
    }

    pub(crate) fn clear_expired_banner(&mut self) -> bool {
        if self
            .banner
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.banner = None;
            return true;
        }
        false
    }

    pub(crate) const fn overlay(&self) -> Option<Overlay> {
        match (self.modal, self.popover) {
            (Some(modal), _) => Some(Overlay::Modal(modal)),
            (None, Some(popover)) => Some(Overlay::Popover(popover)),
            (None, None) => None,
        }
    }

    pub(crate) fn toggle_popover(&mut self, target: Popover) {
        if self.popover == Some(target) {
            self.popover = None;
            return;
        }
        if target == Popover::Lyrics
            && let Some(track) = &self.snapshot.now_playing.track
        {
            self.dispatch(Command::LoadLyrics { track_id: track.id });
        }
        if target == Popover::Devices {
            self.dispatch(Command::RefreshOutputDevices);
        }
        self.modal = None;
        self.popover = Some(target);
    }

    pub(crate) fn open_modal(&mut self, modal: Modal) {
        self.popover = None;
        self.modal = Some(modal);
    }

    pub(crate) fn toggle_modal(&mut self, modal: Modal) {
        if self.modal == Some(modal) {
            self.modal = None;
        } else {
            self.open_modal(modal);
        }
    }

    pub(crate) fn close_overlay(&mut self) -> bool {
        if self.modal.take().is_some() {
            self.pending_tracks.clear();
            return true;
        }
        self.popover.take().is_some()
    }

    pub(crate) fn is_playing(&self) -> bool {
        matches!(
            self.snapshot.connect.session.playback,
            Playback::Playing { .. } | Playback::Buffering { .. }
        )
    }

    pub(crate) fn current_track_id(&self) -> Option<Id> {
        self.snapshot.now_playing.track.as_ref().map(|t| t.id)
    }
}
