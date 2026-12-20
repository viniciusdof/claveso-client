mod covers;
mod favorites;
mod forms;
mod library;
mod nav;
pub(crate) mod smart;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use claveso_core::i18n::Locale;
use claveso_core::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, Favorite, HistoryEntry, Id, Lyrics, MemberRole,
    Playback, Playlist, PlaylistDetail, SearchResults, Track,
};
use claveso_core::{
    AppSnapshot, AuthState, Command, CoreHandle, EventSubscription, LibraryFilter, ProfileId,
    RequestId,
};
use claveso_platform::DesktopMediaControls;
use rune::{Drag, Phase, TextEdit, Waker};

pub(crate) use self::covers::{COVER_LARGE, COVER_THUMB, Covers, ImageOwner};
pub(crate) use self::forms::SignInForm;
pub(crate) use self::nav::{ArtistTab, HomeFilter, Route, SongTab};
pub(crate) use self::smart::SmartEditor;
use crate::theme::{Palette, Theme, ThemeVariant};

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
    ImportPlaylist,
    ExportPlaylist(Id),
    Invite,
    Help,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scrub {
    Progress,
    Volume,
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
    pub(crate) tracks: Vec<Track>,
    pub(crate) tracks_total: i64,
    pub(crate) tracks_cursor: i64,
    pub(crate) genres: Vec<String>,
    pub(crate) favorites: Vec<Favorite>,
    pub(crate) favorites_total: i64,
    pub(crate) favorites_cursor: i64,
    pub(crate) history: Vec<HistoryEntry>,
    pub(crate) history_total: i64,
    pub(crate) history_cursor: i64,
    pub(crate) search_results: Option<SearchResults>,
    pub(crate) search_query: String,
    pub(crate) search_offset: i64,
    pub(crate) search_next: Option<i64>,
    pub(crate) detail: Detail,
    pub(crate) similar_artists: RelatedSection<Artist>,
    pub(crate) top_tracks: RelatedSection<Track>,
    pub(crate) similar_tracks: RelatedSection<Track>,
    pub(crate) track_cache: HashMap<Id, Track>,
    pub(crate) track_lyrics: HashMap<Id, Option<Lyrics>>,
}

/// Search results the client asks for per page.
pub(crate) const SEARCH_LIMIT: i64 = 25;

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
    pub(crate) core: Option<CoreHandle>,
    pub(crate) events: Option<EventSubscription>,
    pub(crate) media_controls: Option<Arc<DesktopMediaControls>>,
    pub(crate) snapshot: Arc<AppSnapshot>,
    pub(crate) theme: Theme,

    pub(crate) route: Route,
    pub(crate) history_stack: Vec<Route>,
    pub(crate) home_filter: HomeFilter,
    pub(crate) song_tab: SongTab,
    pub(crate) artist_tab: ArtistTab,
    pub(crate) playlists_expanded: bool,
    pub(crate) popover: Option<Popover>,
    pub(crate) modal: Option<Modal>,
    pub(crate) banner: Option<Banner>,
    pub(crate) scrub: Option<(Scrub, f32)>,
    pub(crate) playback_second: Option<u64>,
    pub(crate) tracks_loading: bool,

    pub(crate) library: Library,
    pub(crate) pending: Pending,
    pub(crate) covers: Covers,

    pub(crate) search_input: TextEdit,
    pub(crate) page_filter: TextEdit,
    pub(crate) playlist_name: TextEdit,
    pub(crate) playlist_path: TextEdit,
    pub(crate) export_target: Option<(RequestId, Id, PathBuf)>,
    pub(crate) filter_input: TextEdit,
    pub(crate) pending_tracks: Vec<Id>,
    pub(crate) sign_in: SignInForm,
    pub(crate) invite_username: TextEdit,
    pub(crate) invite_role: MemberRole,
    pub(crate) smart: SmartEditor,
    pub(crate) smart_error: Option<String>,
    pub(crate) bootstrapped_profile: Option<ProfileId>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            core: None,
            events: None,
            media_controls: None,
            snapshot: Arc::new(AppSnapshot::default()),
            theme: Theme::new(ThemeVariant::Dark),
            route: Route::Home,
            history_stack: Vec::new(),
            home_filter: HomeFilter::All,
            song_tab: SongTab::Lyrics,
            artist_tab: ArtistTab::Overview,
            playlists_expanded: true,
            popover: None,
            modal: None,
            banner: None,
            scrub: None,
            playback_second: None,
            tracks_loading: false,
            library: Library::default(),
            pending: Pending::default(),
            covers: Covers::default(),
            search_input: TextEdit::default(),
            page_filter: TextEdit::default(),
            playlist_name: TextEdit::default(),
            playlist_path: TextEdit::default(),
            export_target: None,
            filter_input: TextEdit::default(),
            pending_tracks: Vec::new(),
            sign_in: SignInForm::default(),
            invite_username: TextEdit::default(),
            invite_role: MemberRole::Contributor,
            smart: SmartEditor::default(),
            smart_error: None,
            bootstrapped_profile: None,
        }
    }
}

impl AppState {
    pub(crate) fn with_media_controls(media_controls: Arc<DesktopMediaControls>) -> Self {
        Self {
            media_controls: Some(media_controls),
            ..Self::default()
        }
    }

    pub(crate) fn attach_image_cache(&mut self, waker: Waker) {
        self.covers.attach(waker);
    }

    pub(crate) fn attach_core(&mut self, core: CoreHandle) {
        self.events = Some(core.subscribe());
        self.snapshot = core.snapshot();
        let theme = self.snapshot.ui.theme;
        self.set_theme(theme);
        self.core = Some(core);
        self.sync_auth_bootstrap();
    }

    pub(crate) fn dispatch(&self, cmd: Command) {
        self.request(cmd);
    }

    pub(crate) fn request(&self, cmd: Command) -> Option<RequestId> {
        self.core.as_ref().map(|core| core.dispatch(cmd))
    }

    pub(crate) fn palette(&self) -> Palette {
        self.theme.palette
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

    pub(crate) fn set_theme(&mut self, variant: ThemeVariant) {
        self.theme = Theme::new(variant);
    }

    pub(crate) fn select_theme(&self, variant: ThemeVariant) {
        self.dispatch(Command::SetTheme { variant });
    }

    pub(crate) fn toggle_theme(&mut self) {
        self.dispatch(Command::ToggleTheme);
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

    /// Tracks a slider drag locally and returns the final ratio only when the drag is released.
    pub(crate) fn scrub_drag(&mut self, target: Scrub, drag: &Drag) -> Option<f32> {
        let ratio = if drag.w <= 0.0 {
            0.0
        } else {
            (drag.x / drag.w).clamp(0.0, 1.0)
        };
        match drag.phase {
            Phase::Down | Phase::Move => {
                self.scrub = Some((target, ratio));
                None
            }
            Phase::Up => {
                self.scrub = None;
                (!drag.cancelled()).then_some(ratio)
            }
        }
    }

    pub(crate) fn is_playing(&self) -> bool {
        matches!(
            self.snapshot.connect.session.playback,
            Playback::Playing { .. } | Playback::Buffering { .. }
        )
    }
}
