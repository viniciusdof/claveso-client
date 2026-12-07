use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use claveso_core::protocol::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistRef, HistoryEntry, HistoryKind, Id, Lyrics,
    LyricsText, Playlist, PlaylistDetail, Repeat, SearchResults, Track,
};
use claveso_core::{
    AppSnapshot, AudioQuality, AuthState, ConnectStatus, ProfileId, ReplayGainMode,
};
use opentui::prelude::SelectOption;

use crate::theme::ThemeVariant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Home,
    Search,
    Albums,
    AlbumDetail(Id),
    Artists,
    ArtistDetail(Id),
    Playlists,
    PlaylistDetail(Id),
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlbumTab {
    Tracks,
    Lyrics,
    Credits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtistTab {
    Overview,
    Albums,
    About,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Modal {
    None,
    SignIn,
    Lyrics,
    Queue,
    Devices,
    AddToPlaylist { track_id: Id, track_title: String },
    CreatePlaylist,
    RenamePlaylist { id: Id, current_name: String },
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusArea {
    Sidebar,
    Main,
    SearchInput,
    Modal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SidebarAction {
    Navigate(Route),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MainAction {
    OpenAlbum(Id),
    OpenArtist(Id),
    OpenPlaylist(Id),
    PlayAlbumTrack { album_id: Id, start_index: usize },
    PlayPlaylistTrack { playlist_id: Id, start_index: usize },
    PlayTrack(Id),
    SetQuality(AudioQuality),
    SetReplayGain(ReplayGainMode),
    ToggleTheme,
    SelectProfile(ProfileId),
    OpenSignIn,
    SignOut,
    FlushHistory,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ModalAction {
    SkipToQueue(usize),
    TransferToDevice(Id),
    AddToPlaylist {
        playlist_id: Id,
        revision: i64,
        track_id: Id,
    },
    SeekToMs(u64),
    None,
}

const BANNER_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub(crate) struct StatusBanner {
    pub(crate) message: String,
    pub(crate) is_error: bool,
    pub(crate) expires_at: Instant,
}

pub(crate) struct UiState {
    pub(crate) remote_mode: bool,
    pub(crate) theme: ThemeVariant,
    pub(crate) route: Route,
    pub(crate) history_stack: Vec<Route>,
    pub(crate) focus: FocusArea,
    pub(crate) modal: Modal,
    pub(crate) album_tab: AlbumTab,
    pub(crate) artist_tab: ArtistTab,
    pub(crate) playlists_expanded: bool,

    pub(crate) albums: Vec<Album>,
    pub(crate) artists: Vec<Artist>,
    pub(crate) playlists: Vec<Playlist>,
    pub(crate) history: Vec<HistoryEntry>,
    pub(crate) search_query: String,
    pub(crate) search_results: Option<SearchResults>,
    pub(crate) current_album: Option<AlbumDetail>,
    pub(crate) current_artist: Option<ArtistDetail>,
    pub(crate) current_playlist: Option<PlaylistDetail>,
    pub(crate) track_cache: HashMap<Id, Track>,
    pub(crate) track_lyrics: HashMap<Id, Option<Lyrics>>,

    pub(crate) sidebar_actions: Vec<SidebarAction>,
    pub(crate) main_actions: Vec<MainAction>,
    pub(crate) modal_actions: Vec<ModalAction>,
    pub(crate) status_banner: Option<StatusBanner>,
    pub(crate) last_lyrics_key: Option<(Option<Id>, Option<usize>)>,
    pub(crate) bootstrapped_profile: Option<ProfileId>,
}

impl UiState {
    pub(crate) fn new(remote_mode: bool, theme: ThemeVariant) -> Self {
        Self {
            remote_mode,
            theme,
            route: Route::Home,
            history_stack: Vec::new(),
            focus: FocusArea::Main,
            modal: Modal::None,
            album_tab: AlbumTab::Tracks,
            artist_tab: ArtistTab::Overview,
            playlists_expanded: true,
            albums: Vec::new(),
            artists: Vec::new(),
            playlists: Vec::new(),
            history: Vec::new(),
            search_query: String::new(),
            search_results: None,
            current_album: None,
            current_artist: None,
            current_playlist: None,
            track_cache: HashMap::new(),
            track_lyrics: HashMap::new(),
            sidebar_actions: Vec::new(),
            main_actions: Vec::new(),
            modal_actions: Vec::new(),
            status_banner: None,
            last_lyrics_key: None,
            bootstrapped_profile: None,
        }
    }

    pub(crate) fn set_banner(&mut self, message: impl Into<String>, is_error: bool) {
        self.status_banner = Some(StatusBanner {
            message: message.into(),
            is_error,
            expires_at: Instant::now() + BANNER_TTL,
        });
    }

    pub(crate) fn clear_expired_banner(&mut self) -> bool {
        if self
            .status_banner
            .as_ref()
            .is_some_and(|b| Instant::now() >= b.expires_at)
        {
            self.status_banner = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn navigate(&mut self, next: Route) {
        if self.route != next {
            self.history_stack.push(self.route);
            if self.history_stack.len() > 32 {
                let _ = self.history_stack.remove(0);
            }
            self.route = next;
            self.album_tab = AlbumTab::Tracks;
            self.artist_tab = ArtistTab::Overview;
        }
    }

    pub(crate) fn navigate_back(&mut self) -> Option<Route> {
        let prev = self.history_stack.pop()?;
        self.route = prev;
        self.album_tab = AlbumTab::Tracks;
        self.artist_tab = ArtistTab::Overview;
        Some(prev)
    }

    pub(crate) fn remember_tracks(&mut self, tracks: &[Track]) {
        for track in tracks {
            self.track_cache.insert(track.id, track.clone());
        }
    }

    pub(crate) fn selected_track(
        &self,
        main_index: usize,
        snap: &AppSnapshot,
    ) -> Option<(Id, String)> {
        match self.main_actions.get(main_index) {
            Some(MainAction::PlayAlbumTrack { start_index, .. }) => self
                .current_album
                .as_ref()
                .and_then(|d| d.tracks.get(*start_index))
                .map(|t| (t.id, t.title.clone())),
            Some(MainAction::PlayPlaylistTrack { start_index, .. }) => self
                .current_playlist
                .as_ref()
                .and_then(|d| d.entries.get(*start_index))
                .map(|e| {
                    let title = e
                        .track
                        .as_ref()
                        .map_or_else(|| format!("Track #{}", e.track_id), |t| t.title.clone());
                    (e.track_id, title)
                }),
            Some(MainAction::PlayTrack(id)) => {
                let title = self
                    .track_cache
                    .get(id)
                    .or_else(|| snap.queue_tracks.get(id))
                    .map_or_else(|| format!("Track #{id}"), |t| t.title.clone());
                Some((*id, title))
            }
            _ => snap
                .now_playing
                .track
                .as_ref()
                .map(|t| (t.id, t.title.clone())),
        }
    }

    pub(crate) fn build_sidebar(&mut self) -> Vec<SelectOption> {
        let mut options = Vec::new();
        let mut actions = Vec::new();

        let base = [
            ("Home", Route::Home),
            ("Search", Route::Search),
            ("Albums", Route::Albums),
            ("Artists", Route::Artists),
            (
                if self.playlists_expanded {
                    "▾ Playlists"
                } else {
                    "▸ Playlists"
                },
                Route::Playlists,
            ),
        ];
        for (label, route) in base {
            options.push(SelectOption::new(label, ""));
            actions.push(SidebarAction::Navigate(route));
        }

        if self.playlists_expanded {
            for pl in self.playlists.iter().take(12) {
                options.push(SelectOption::new(format!("  · {}", pl.name), ""));
                actions.push(SidebarAction::Navigate(Route::PlaylistDetail(pl.id)));
            }
        }

        options.push(SelectOption::new("History", ""));
        actions.push(SidebarAction::Navigate(Route::History));
        options.push(SelectOption::new("Settings", ""));
        actions.push(SidebarAction::Navigate(Route::Settings));

        self.sidebar_actions = actions;
        options
    }

    pub(crate) fn build_main(&mut self, snap: &AppSnapshot) -> (String, String, Vec<SelectOption>) {
        let mut options = Vec::new();
        let mut actions = Vec::new();

        let (title, subtitle) = match self.route {
            Route::Home => self.build_home_items(snap, &mut options, &mut actions),
            Route::Search => self.build_search_items(&mut options, &mut actions),
            Route::Albums => self.build_albums_items(&mut options, &mut actions),
            Route::AlbumDetail(id) => self.build_album_detail_items(id, &mut options, &mut actions),
            Route::Artists => self.build_artists_items(&mut options, &mut actions),
            Route::ArtistDetail(id) => {
                self.build_artist_detail_items(id, &mut options, &mut actions)
            }
            Route::Playlists => self.build_playlists_items(&mut options, &mut actions),
            Route::PlaylistDetail(id) => {
                self.build_playlist_detail_items(id, &mut options, &mut actions)
            }
            Route::History => self.build_history_items(snap, &mut options, &mut actions),
            Route::Settings => self.build_settings_items(snap, &mut options, &mut actions),
        };

        if options.is_empty() {
            options.push(SelectOption::new(
                "No items yet",
                "Press / to search or navigate the sidebar",
            ));
            actions.push(MainAction::None);
        }

        self.main_actions = actions;
        (title, subtitle, options)
    }

    fn build_home_items(
        &self,
        snap: &AppSnapshot,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        for album in self.albums.iter().take(6) {
            let desc = format!(
                "{} · {} tracks · {}",
                format_artists(&album.artists),
                album.track_count,
                format_duration_ms(album.duration_ms.max(0).cast_unsigned())
            );
            options.push(SelectOption::new(format!("Album  {}", album.title), desc));
            actions.push(MainAction::OpenAlbum(album.id));
        }
        for pl in self.playlists.iter().take(4) {
            let count = pl
                .track_count
                .map_or_else(|| "Smart".to_owned(), |c| format!("{c} tracks"));
            options.push(SelectOption::new(format!("List   {}", pl.name), count));
            actions.push(MainAction::OpenPlaylist(pl.id));
        }
        for artist in self.artists.iter().take(4) {
            options.push(SelectOption::new(format!("Artist {}", artist.name), ""));
            actions.push(MainAction::OpenArtist(artist.id));
        }
        let subtitle = match &snap.auth {
            AuthState::SignedIn { user, .. } => format!(
                "Welcome back, {}  ·  {} albums · {} playlists · {} artists",
                user.username,
                self.albums.len(),
                self.playlists.len(),
                self.artists.len()
            ),
            AuthState::SigningIn { .. } => "Signing in to server...".to_owned(),
            AuthState::SignedOut => "Sign in to browse and stream your Claveso library".to_owned(),
        };
        ("Home".to_owned(), subtitle)
    }

    fn build_search_items(
        &self,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        if let Some(res) = &self.search_results {
            for track in &res.tracks {
                let desc = format!(
                    "{} · {} · {}",
                    format_artists(&track.artists),
                    track.album.as_ref().map_or("Single", |a| a.title.as_str()),
                    format_duration_ms(track.duration_ms.max(0).cast_unsigned())
                );
                options.push(SelectOption::new(format!("Track  {}", track.title), desc));
                actions.push(MainAction::PlayTrack(track.id));
            }
            for album in &res.albums {
                let desc = format!(
                    "{} · {} tracks",
                    format_artists(&album.artists),
                    album.track_count
                );
                options.push(SelectOption::new(format!("Album  {}", album.title), desc));
                actions.push(MainAction::OpenAlbum(album.id));
            }
            for artist in &res.artists {
                options.push(SelectOption::new(format!("Artist {}", artist.name), ""));
                actions.push(MainAction::OpenArtist(artist.id));
            }
            let subtitle = format!(
                "Query {:?}  ·  {} tracks · {} albums · {} artists  ([/] edit)",
                self.search_query,
                res.tracks.len(),
                res.albums.len(),
                res.artists.len()
            );
            ("Search".to_owned(), subtitle)
        } else {
            (
                "Search".to_owned(),
                "Press / to type a search query and Enter to search".to_owned(),
            )
        }
    }

    fn build_albums_items(
        &self,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        for album in &self.albums {
            let year = album.release_date.as_deref().unwrap_or("");
            let desc = if year.is_empty() {
                format!(
                    "{} · {} tracks · {}",
                    format_artists(&album.artists),
                    album.track_count,
                    format_duration_ms(album.duration_ms.max(0).cast_unsigned())
                )
            } else {
                format!(
                    "{} · {} · {} tracks · {}",
                    format_artists(&album.artists),
                    year,
                    album.track_count,
                    format_duration_ms(album.duration_ms.max(0).cast_unsigned())
                )
            };
            options.push(SelectOption::new(album.title.clone(), desc));
            actions.push(MainAction::OpenAlbum(album.id));
        }
        (
            "Albums".to_owned(),
            format!("{} albums  ·  [Enter] Open", self.albums.len()),
        )
    }

    fn build_album_detail_items(
        &self,
        id: Id,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        let Some(detail) = self.current_album.as_ref().filter(|d| d.album.id == id) else {
            return ("Album".to_owned(), "Loading album...".to_owned());
        };
        for (idx, track) in detail.tracks.iter().enumerate() {
            let num = track
                .track_number
                .map_or_else(|| format!("{:>2}", idx + 1), |n| format!("{n:>2}"));
            let spec = format_track_audio_spec(track);
            let desc = format!(
                "{} · {} · {}",
                format_artists(&track.artists),
                format_duration_ms(track.duration_ms.max(0).cast_unsigned()),
                spec
            );
            options.push(SelectOption::new(format!("{num}. {}", track.title), desc));
            actions.push(MainAction::PlayAlbumTrack {
                album_id: detail.album.id,
                start_index: idx,
            });
        }
        let year = detail.album.release_date.as_deref().unwrap_or("");
        let subtitle = format!(
            "{} {}· {} tracks · [Enter] Play  [a] Add to playlist  [Backspace] Back",
            format_artists(&detail.album.artists),
            if year.is_empty() {
                String::new()
            } else {
                format!("({year}) ")
            },
            detail.tracks.len()
        );
        (detail.album.title.clone(), subtitle)
    }

    fn build_artists_items(
        &self,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        for artist in &self.artists {
            options.push(SelectOption::new(artist.name.clone(), ""));
            actions.push(MainAction::OpenArtist(artist.id));
        }
        (
            "Artists".to_owned(),
            format!("{} artists  ·  [Enter] Open", self.artists.len()),
        )
    }

    fn build_artist_detail_items(
        &self,
        id: Id,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        let Some(detail) = self.current_artist.as_ref().filter(|d| d.artist.id == id) else {
            return ("Artist".to_owned(), "Loading artist...".to_owned());
        };
        for album in &detail.albums {
            let desc = format!(
                "{} · {} tracks · {}",
                album.release_date.as_deref().unwrap_or("Unknown year"),
                album.track_count,
                format_duration_ms(album.duration_ms.max(0).cast_unsigned())
            );
            options.push(SelectOption::new(album.title.clone(), desc));
            actions.push(MainAction::OpenAlbum(album.id));
        }
        (
            detail.artist.name.clone(),
            format!(
                "{} albums  ·  [Enter] Open album  [Backspace] Back",
                detail.albums.len()
            ),
        )
    }

    fn build_playlists_items(
        &self,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        for pl in &self.playlists {
            let kind = if pl.rules.is_some() {
                "Smart"
            } else {
                "Playlist"
            };
            let count = pl
                .track_count
                .map_or_else(|| "dynamic".to_owned(), |c| format!("{c} tracks"));
            let dur = pl.duration_ms.map_or_else(String::new, |ms| {
                format!(" · {}", format_duration_ms(ms.max(0).cast_unsigned()))
            });
            options.push(SelectOption::new(
                pl.name.clone(),
                format!("{kind} · {count}{dur}"),
            ));
            actions.push(MainAction::OpenPlaylist(pl.id));
        }
        (
            "Playlists".to_owned(),
            format!(
                "{} playlists  ·  [n] New  [r] Rename  [d] Delete  [Enter] Open",
                self.playlists.len()
            ),
        )
    }

    fn build_playlist_detail_items(
        &self,
        id: Id,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        let Some(detail) = self
            .current_playlist
            .as_ref()
            .filter(|d| d.playlist.id == id)
        else {
            return ("Playlist".to_owned(), "Loading playlist...".to_owned());
        };
        for (idx, entry) in detail.entries.iter().enumerate() {
            let (title, desc) = if let Some(track) = &entry.track {
                (
                    format!("{:>2}. {}", idx + 1, track.title),
                    format!(
                        "{} · {}",
                        format_artists(&track.artists),
                        format_duration_ms(track.duration_ms.max(0).cast_unsigned())
                    ),
                )
            } else {
                (
                    format!("{:>2}. Unavailable track #{}", idx + 1, entry.track_id),
                    "Unavailable".to_owned(),
                )
            };
            options.push(SelectOption::new(title, desc));
            actions.push(MainAction::PlayPlaylistTrack {
                playlist_id: detail.playlist.id,
                start_index: idx,
            });
        }
        (
            detail.playlist.name.clone(),
            format!(
                "{} tracks · rev {}  ·  [Enter] Play  [r] Rename  [d] Remove  [K/J] Reorder",
                detail.entries.len(),
                detail.playlist.revision
            ),
        )
    }

    fn build_history_items(
        &self,
        snap: &AppSnapshot,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        for entry in &self.history {
            let kind = match entry.kind {
                HistoryKind::Play => "Played",
                HistoryKind::Skip => "Skipped",
            };
            let title = entry.track_id.map_or_else(
                || "Deleted track".to_owned(),
                |id| {
                    self.track_cache
                        .get(&id)
                        .or_else(|| snap.queue_tracks.get(&id))
                        .map_or_else(|| format!("Track #{id}"), |t| t.title.clone())
                },
            );
            let desc = format!(
                "{kind} · listened {}",
                format_duration_ms(entry.listened_ms)
            );
            options.push(SelectOption::new(title, desc));
            actions.push(
                entry
                    .track_id
                    .map_or(MainAction::None, MainAction::PlayTrack),
            );
        }
        (
            "History".to_owned(),
            format!(
                "{} entries · {} queued offline  ·  [Enter] Play",
                self.history.len(),
                snap.pending_history_count
            ),
        )
    }

    fn build_settings_items(
        &self,
        snap: &AppSnapshot,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<MainAction>,
    ) -> (String, String) {
        let quality = &snap.playback.audio_quality;
        options.push(SelectOption::new(
            format!(
                "{} Audio Quality: Original",
                if *quality == AudioQuality::Original {
                    "●"
                } else {
                    "○"
                }
            ),
            "Direct lossless/original stream from server",
        ));
        actions.push(MainAction::SetQuality(AudioQuality::Original));

        if let AuthState::SignedIn { server_info, .. } = &snap.auth {
            for prof in &server_info.transcode_profiles {
                let active =
                    matches!(quality, AudioQuality::Transcode { profile } if *profile == prof.id);
                options.push(SelectOption::new(
                    format!(
                        "{} Audio Quality: {}",
                        if active { "●" } else { "○" },
                        prof.id
                    ),
                    format!(
                        "{} / {} · {} kbps",
                        prof.codec, prof.container, prof.bitrate_kbps
                    ),
                ));
                actions.push(MainAction::SetQuality(AudioQuality::Transcode {
                    profile: prof.id.clone(),
                }));
            }
        }

        for (mode, label, desc) in [
            (ReplayGainMode::Off, "Off", "Disable loudness normalization"),
            (
                ReplayGainMode::Track,
                "Track",
                "Normalize each track independently",
            ),
            (
                ReplayGainMode::Album,
                "Album",
                "Preserve album dynamic relationships",
            ),
        ] {
            let active = snap.playback.replay_gain_mode == mode;
            options.push(SelectOption::new(
                format!("{} ReplayGain: {label}", if active { "●" } else { "○" }),
                desc,
            ));
            actions.push(MainAction::SetReplayGain(mode));
        }

        options.push(SelectOption::new(
            format!(
                "Theme: {}  (press Enter or t to toggle)",
                self.theme.label()
            ),
            "Aligned with claveso-server terminal themes",
        ));
        actions.push(MainAction::ToggleTheme);

        options.push(SelectOption::new(
            format!(
                "Flush Offline History ({} pending)",
                snap.pending_history_count
            ),
            "Upload queued listens immediately",
        ));
        actions.push(MainAction::FlushHistory);

        for profile in snap.profiles.iter() {
            let is_active = snap.active_profile_id.as_ref() == Some(&profile.id);
            options.push(SelectOption::new(
                format!(
                    "{} Profile: {} ({})",
                    if is_active { "●" } else { "○" },
                    profile.label,
                    profile.username
                ),
                profile.base_url.clone(),
            ));
            actions.push(MainAction::SelectProfile(profile.id.clone()));
        }

        options.push(SelectOption::new(
            "+ Add / Sign in to server profile",
            "Open login dialog",
        ));
        actions.push(MainAction::OpenSignIn);

        if matches!(snap.auth, AuthState::SignedIn { .. }) {
            options.push(SelectOption::new(
                "Sign out active profile",
                "Revoke this client device token",
            ));
            actions.push(MainAction::SignOut);
        }

        (
            "Settings".to_owned(),
            "Audio quality, ReplayGain 2.0, themes, and server profiles".to_owned(),
        )
    }

    pub(crate) fn build_modal(
        &mut self,
        snap: &AppSnapshot,
    ) -> (String, String, Vec<SelectOption>, Option<usize>) {
        let mut options = Vec::new();
        let mut actions = Vec::new();
        let mut highlight_row = None;

        let (title, hint) = match self.modal.clone() {
            Modal::Queue => {
                highlight_row = self.build_queue_modal(snap, &mut options, &mut actions);
                (
                    format!(" Queue ({}) ", snap.connect.session.queue.len()),
                    "[Enter] Jump to track  [d] Remove  [Esc] Close".to_owned(),
                )
            }
            Modal::Devices => {
                build_devices_modal(snap, &mut options, &mut actions);
                (
                    " Connect Devices ".to_owned(),
                    "[Enter] Transfer playback  [Esc] Close".to_owned(),
                )
            }
            Modal::Lyrics => {
                let (track_title, active) = build_lyrics_modal(snap, &mut options, &mut actions);
                highlight_row = active;
                (
                    format!(" Lyrics — {track_title} "),
                    "[Enter] Seek to synced line  [Esc / L] Close".to_owned(),
                )
            }
            Modal::AddToPlaylist {
                track_id,
                track_title,
            } => {
                for pl in &self.playlists {
                    if pl.rules.is_some() {
                        continue;
                    }
                    let count = pl
                        .track_count
                        .map_or_else(String::new, |c| format!("{c} tracks"));
                    options.push(SelectOption::new(pl.name.clone(), count));
                    actions.push(ModalAction::AddToPlaylist {
                        playlist_id: pl.id,
                        revision: pl.revision,
                        track_id,
                    });
                }
                (
                    format!(" Add \"{track_title}\" to Playlist "),
                    "[Enter] Add  [Esc] Cancel".to_owned(),
                )
            }
            Modal::Help => {
                for &(keys, desc) in HELP_BINDINGS {
                    options.push(SelectOption::new(keys, desc));
                    actions.push(ModalAction::None);
                }
                (" Keybindings ".to_owned(), "[Esc / ?] Close".to_owned())
            }
            Modal::None | Modal::SignIn | Modal::CreatePlaylist | Modal::RenamePlaylist { .. } => {
                (String::new(), String::new())
            }
        };

        if options.is_empty() {
            options.push(SelectOption::new("Empty", ""));
            actions.push(ModalAction::None);
        }
        self.modal_actions = actions;
        (title, hint, options, highlight_row)
    }

    fn build_queue_modal(
        &self,
        snap: &AppSnapshot,
        options: &mut Vec<SelectOption>,
        actions: &mut Vec<ModalAction>,
    ) -> Option<usize> {
        let current_idx = snap.connect.session.playback.index();
        for (idx, track_id) in snap.connect.session.queue.iter().enumerate() {
            let marker = if current_idx == Some(idx) { "> " } else { "  " };
            let (name, desc) = snap
                .queue_tracks
                .get(track_id)
                .or_else(|| self.track_cache.get(track_id))
                .map_or_else(
                    || (format!("{marker}Track #{track_id}"), String::new()),
                    |t| {
                        (
                            format!("{marker}{}", t.title),
                            format!(
                                "{} · {}",
                                format_artists(&t.artists),
                                format_duration_ms(t.duration_ms.max(0).cast_unsigned())
                            ),
                        )
                    },
                );
            options.push(SelectOption::new(name, desc));
            actions.push(ModalAction::SkipToQueue(idx));
        }
        current_idx
    }
}

fn build_devices_modal(
    snap: &AppSnapshot,
    options: &mut Vec<SelectOption>,
    actions: &mut Vec<ModalAction>,
) {
    let active_id = snap.connect.session.active_device;
    let self_id = snap.connect.device_id;
    for dev in snap.connect.devices.iter() {
        let is_active = active_id == Some(dev.id);
        let is_self = self_id == Some(dev.id);
        let role = if dev.player { "Player" } else { "Remote" };
        let shared = if dev.shared { " · Shared" } else { "" };
        let badge = match (is_active, is_self) {
            (true, true) => "● Active (This device)",
            (true, false) => "● Active",
            (false, true) => "○ This device",
            (false, false) => "○ Available",
        };
        options.push(SelectOption::new(
            format!("{badge}  {}", dev.name),
            format!("{role}{shared}"),
        ));
        actions.push(ModalAction::TransferToDevice(dev.id));
    }
}

fn build_lyrics_modal<'a>(
    snap: &'a AppSnapshot,
    options: &mut Vec<SelectOption>,
    actions: &mut Vec<ModalAction>,
) -> (&'a str, Option<usize>) {
    let pos_ms = snap.playback_position_ms(now_unix_ms()).unwrap_or(0);
    let track_title = snap
        .now_playing
        .track
        .as_ref()
        .map_or("No track playing", |t| t.title.as_str());
    let mut active_row = None;
    if let Some(lyrics) = snap.now_playing.lyrics.as_ref() {
        match &lyrics.text {
            LyricsText::Synced { lines } => {
                active_row = active_lyric_index(lines, pos_ms);
                for (idx, line) in lines.iter().enumerate() {
                    let prefix = if active_row == Some(idx) { "> " } else { "  " };
                    let text = if line.text.trim().is_empty() {
                        "···"
                    } else {
                        line.text.as_str()
                    };
                    options.push(SelectOption::new(
                        format!("{prefix}{text}"),
                        format_duration_ms(line.start_ms),
                    ));
                    actions.push(ModalAction::SeekToMs(line.start_ms));
                }
            }
            LyricsText::Plain { lines } => {
                for line in lines {
                    options.push(SelectOption::new(
                        if line.is_empty() { " " } else { line.as_str() },
                        "",
                    ));
                    actions.push(ModalAction::None);
                }
            }
        }
    } else {
        options.push(SelectOption::new("No lyrics available for this track", ""));
        actions.push(ModalAction::None);
    }
    (track_title, active_row)
}

const HELP_BINDINGS: &[(&str, &str)] = &[
    ("h / l / Tab", "Switch focus between Sidebar and Main pane"),
    (
        "Shift+Tab / { }",
        "Switch detail view tabs (Tracks / Lyrics / Credits)",
    ),
    ("j / k / ↑ / ↓", "Move selection (Shift+Up/Down jumps 5)"),
    ("Enter", "Play track / Open item / Confirm"),
    ("Backspace / Esc", "Navigate back / Close overlay"),
    ("/", "Focus unified Search bar"),
    ("Space", "Play / Pause"),
    ("[ / ]", "Previous / Next track"),
    (", / .", "Seek -10s / +10s"),
    ("- / =", "Volume -5% / +5%"),
    ("z / x", "Toggle Shuffle / Cycle Repeat (Off → All → One)"),
    ("L / Q / D", "Open Lyrics / Queue / Connect Devices overlay"),
    ("a / n / r / d", "Add to playlist / New / Rename / Delete"),
    ("K / J", "Move selected track up / down in playlist"),
    ("t / ? / q", "Toggle Dark/Light theme / Help / Quit"),
];

pub(crate) fn active_lyric_index(
    lines: &[claveso_core::protocol::SyncedLine],
    position_ms: u64,
) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let idx = lines.partition_point(|line| line.start_ms <= position_ms);
    if idx == 0 { Some(0) } else { Some(idx - 1) }
}

pub(crate) const fn next_repeat_mode(current: Repeat) -> Repeat {
    match current {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    }
}

pub(crate) fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub(crate) fn format_artists(artists: &[ArtistRef]) -> String {
    if artists.is_empty() {
        return "Unknown Artist".to_owned();
    }
    artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn format_track_audio_spec(track: &Track) -> String {
    let mut parts = vec![track.format.to_ascii_uppercase()];
    if let Some(hz) = track.sample_rate_hz {
        parts.push(format!("{}.{} kHz", hz / 1_000, (hz % 1_000) / 100));
    }
    if let Some(bits) = track.bit_depth {
        parts.push(format!("{bits}-bit"));
    } else if let Some(kbps) = track.bitrate_kbps {
        parts.push(format!("{kbps} kbps"));
    }
    parts.join(" · ")
}

pub(crate) fn format_track_credits(track: &Track) -> String {
    let mut lines = vec![
        format!("Track:   {}", track.title),
        format!("Artists: {}", format_artists(&track.artists)),
        format!("Format:  {}", format_track_audio_spec(track)),
    ];
    if !track.genres.is_empty() {
        lines.push(format!("Genres:  {}", track.genres.join(", ")));
    }
    if let Some(rg) = &track.replay_gain {
        lines.push(format!(
            "ReplayGain: {:+.2} dB (peak {:.3})",
            rg.track_gain_db, rg.track_peak
        ));
    }
    if !track.credits.is_empty() {
        lines.push(String::new());
        lines.push("Credits:".to_owned());
        for credit in &track.credits {
            let role = credit.role.as_str();
            if let Some(inst) = &credit.instrument {
                lines.push(format!("  {role} ({inst}): {}", credit.artist.name));
            } else {
                lines.push(format!("  {role}: {}", credit.artist.name));
            }
        }
    }
    lines.join("\n")
}

pub(crate) fn connect_status_badge(status: ConnectStatus) -> &'static str {
    match status {
        ConnectStatus::Connected => "● Connected",
        ConnectStatus::Connecting => "◌ Connecting",
        ConnectStatus::Reconnecting => "◌ Reconnecting",
        ConnectStatus::Disconnected => "○ Disconnected",
        ConnectStatus::Closed => "× Closed",
    }
}

pub(crate) fn slugify_profile_id(label: &str, base_url: &str) -> Result<ProfileId, String> {
    let source = if label.trim().is_empty() {
        base_url
    } else {
        label
    };
    let mut slug = String::new();
    for ch in source.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    let candidate = if trimmed.is_empty() {
        "default"
    } else {
        trimmed
    };
    ProfileId::new(candidate).map_err(|e| e.to_string())
}

pub(crate) fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use claveso_core::protocol::SyncedLine;

    use super::*;

    #[test]
    fn active_lyric_index_tracks_current_timestamp() {
        let lines = vec![
            SyncedLine {
                start_ms: 1_000,
                text: "First".to_owned(),
            },
            SyncedLine {
                start_ms: 5_000,
                text: "Second".to_owned(),
            },
            SyncedLine {
                start_ms: 10_000,
                text: "Third".to_owned(),
            },
        ];
        assert_eq!(active_lyric_index(&lines, 0), Some(0));
        assert_eq!(active_lyric_index(&lines, 4_999), Some(0));
        assert_eq!(active_lyric_index(&lines, 5_000), Some(1));
        assert_eq!(active_lyric_index(&lines, 12_000), Some(2));
        assert_eq!(active_lyric_index(&[], 5_000), None);
    }

    #[test]
    fn format_duration_and_slugify_handle_edge_cases() {
        assert_eq!(format_duration_ms(0), "00:00");
        assert_eq!(format_duration_ms(225_000), "03:45");
        assert_eq!(
            slugify_profile_id("My Home Server!", "http://127.0.0.1:3000")
                .map(|id| id.as_str().to_owned()),
            Ok("my-home-server".to_owned())
        );
        assert_eq!(
            slugify_profile_id("", "http://127.0.0.1:3000").map(|id| id.as_str().to_owned()),
            Ok("http-127-0-0-1-3000".to_owned())
        );
    }
}
