mod forms;
mod library;
mod nav;
pub(crate) mod smart;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use claveso_core::i18n::Locale;
use claveso_core::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, Favorite, HistoryEntry, Id, Lyrics, MemberRole,
    Playback, Playlist, PlaylistDetail, SearchResults, Track,
};
use claveso_core::{
    AppSnapshot, AuthState, Command, CoreHandle, EventSubscription, LibraryFilter, ProfileId,
    RequestId,
};

pub(crate) use self::forms::SignInForm;
pub(crate) use self::nav::{ArtistTab, HomeFilter, Route, SongTab};
pub(crate) use self::smart::{SmartAction, SmartEditor, SmartPromptKind};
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
    Filters,
    Genres,
    SmartRules,
    SmartPrompt,
    ImportPlaylist,
    ExportPlaylist(Id),
    Invite,
    Help,
}

/// Whichever floating layer is on top; modals win over popovers like in `claveso-desktop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overlay {
    Modal(Modal),
    Popover(Popover),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RelatedSection<T> {
    pub(crate) items: Vec<T>,
    pub(crate) sources: Vec<String>,
    pub(crate) pending: bool,
    pub(crate) loaded: bool,
}

impl<T> Default for RelatedSection<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            sources: Vec::new(),
            pending: false,
            loaded: false,
        }
    }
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
    pub(crate) filter: LibraryFilter,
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
    pub(crate) tracks: Vec<Track>,
    pub(crate) tracks_total: i64,
    pub(crate) tracks_cursor: i64,
    pub(crate) genres: Vec<String>,
    pub(crate) favorites: Vec<Favorite>,
    pub(crate) favorites_total: i64,
    pub(crate) favorites_cursor: i64,
    pub(crate) search_results: Option<SearchResults>,
    pub(crate) detail: Detail,
    pub(crate) similar_artists: RelatedSection<Artist>,
    pub(crate) top_tracks: RelatedSection<Track>,
    pub(crate) similar_tracks: RelatedSection<Track>,
    pub(crate) track_cache: HashMap<Id, Track>,
    pub(crate) track_lyrics: HashMap<Id, Option<Lyrics>>,
}

/// Latest request per single-slot view, so late replies to abandoned requests are dropped.
#[derive(Default)]
pub(crate) struct Pending {
    pub(crate) detail: Option<RequestId>,
    pub(crate) search: Option<RequestId>,
    pub(crate) sign_in: Option<RequestId>,
    pub(crate) smart: Option<RequestId>,
    pub(crate) similar_artists: Option<RequestId>,
    pub(crate) top_tracks: Option<RequestId>,
    pub(crate) similar_tracks: Option<RequestId>,
    pub(crate) discarded_related: Vec<RequestId>,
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
    pub(crate) data_version: u64,
    pub(crate) tracks_loading: bool,

    pub(crate) search_query: String,
    pub(crate) search_offset: i64,
    pub(crate) search_next: Option<i64>,
    pub(crate) page_filter: String,
    pub(crate) export_target: Option<(RequestId, Id, PathBuf)>,
    pub(crate) pending_tracks: Vec<Id>,
    pub(crate) bootstrapped_profile: Option<ProfileId>,
    pub(crate) smart: SmartEditor,
    pub(crate) smart_prompt: Option<SmartPromptKind>,
    pub(crate) smart_error: Option<String>,
    pub(crate) invite_role: MemberRole,
}

/// Search results the client asks for per page.
pub(crate) const SEARCH_LIMIT: i64 = 25;

/// Everything a repaint depends on, so unchanged wakes can skip rebuilding the screen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ViewKey {
    route: Route,
    focus: Focus,
    home_filter: HomeFilter,
    song_tab: SongTab,
    artist_tab: ArtistTab,
    playlists_expanded: bool,
    remote_mode: bool,
    theme: ThemeVariant,
    locale: Locale,
    overlay: Option<Overlay>,
    banner: Option<Banner>,
    page_filter: String,
    invite_role: MemberRole,
    search_query: String,
    version: u64,
    profile: Option<ProfileId>,
    now_playing: Option<Id>,
    playing: bool,
    pending_history: usize,
    albums: (usize, i64, i64),
    artists: (usize, i64, i64),
    playlists: (usize, i64, i64),
    tracks: (usize, i64, i64),
    favorites: (usize, i64, i64),
    history: (usize, i64, i64),
    genres: usize,
    detail: Option<Id>,
    search: (usize, usize, usize),
}

impl AppState {
    pub(crate) fn view_key(&self) -> ViewKey {
        let library = &self.library;
        let detail = match &library.detail {
            Detail::Album(detail) => Some(detail.album.id),
            Detail::Artist(detail) => Some(detail.artist.id),
            Detail::Playlist(detail) => Some(detail.playlist.id),
            Detail::None => None,
        };
        let search = library
            .search_results
            .as_ref()
            .map_or((0, 0, 0), |results| {
                (
                    results.tracks.len(),
                    results.albums.len(),
                    results.artists.len(),
                )
            });
        ViewKey {
            route: self.route,
            focus: self.focus,
            home_filter: self.home_filter,
            song_tab: self.song_tab,
            artist_tab: self.artist_tab,
            playlists_expanded: self.playlists_expanded,
            remote_mode: self.remote_mode,
            theme: self.theme,
            locale: self.snapshot.ui.locale(),
            overlay: self.overlay(),
            banner: self.banner.as_ref().map(|(banner, _)| banner.clone()),
            page_filter: self.page_filter.clone(),
            invite_role: self.invite_role,
            search_query: self.search_query.clone(),
            version: self.data_version,
            profile: self.snapshot.active_profile_id.clone(),
            now_playing: self
                .snapshot
                .now_playing
                .track
                .as_ref()
                .map(|track| track.id),
            playing: self.is_playing(),
            pending_history: self.snapshot.pending_history_count,
            albums: (
                library.albums.len(),
                library.albums_total,
                library.albums_cursor,
            ),
            artists: (
                library.artists.len(),
                library.artists_total,
                library.artists_cursor,
            ),
            playlists: (
                library.playlists.len(),
                library.playlists_total,
                library.playlists_cursor,
            ),
            tracks: (
                library.tracks.len(),
                library.tracks_total,
                library.tracks_cursor,
            ),
            favorites: (
                library.favorites.len(),
                library.favorites_total,
                library.favorites_cursor,
            ),
            history: (
                library.history.len(),
                library.history_total,
                library.history_cursor,
            ),
            genres: library.genres.len(),
            detail,
            search,
        }
    }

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
            data_version: 0,
            tracks_loading: false,
            search_query: String::new(),
            search_offset: 0,
            search_next: None,
            page_filter: String::new(),
            export_target: None,
            pending_tracks: Vec::new(),
            bootstrapped_profile: None,
            smart: SmartEditor::default(),
            smart_prompt: None,
            smart_error: None,
            invite_role: MemberRole::Contributor,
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

    pub(crate) fn locale(&self) -> Locale {
        self.snapshot.ui.locale()
    }

    pub(crate) fn server_connectors(&self) -> &[claveso_core::protocol::EnabledConnector] {
        match &self.snapshot.auth {
            AuthState::SignedIn { server_info, .. } => &server_info.connectors,
            _ => &[],
        }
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
        self.pending.smart = None;
        self.smart_prompt = None;
        self.smart_error = None;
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
        if let Some(modal) = self.modal.take() {
            self.pending_tracks.clear();
            if matches!(modal, Modal::SmartRules | Modal::SmartPrompt) {
                self.pending.smart = None;
            }
            self.smart_prompt = None;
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
