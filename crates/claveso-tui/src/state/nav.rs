use claveso_core::protocol::Id;
use claveso_core::{Command, RequestId, album_query, artist_query, is_page_complete, page_query};

use super::{AppState, Detail, Focus};

const HISTORY_LIMIT: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Route {
    Home,
    Search,
    Albums,
    AlbumDetail(Id),
    Artists,
    ArtistDetail(Id),
    Playlists,
    PlaylistDetail(Id),
    SongDetail(Id),
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SongTab {
    Lyrics,
    Credits,
    AudioSpec,
}

impl SongTab {
    pub(crate) const ALL: [Self; 3] = [Self::Lyrics, Self::Credits, Self::AudioSpec];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Lyrics => "Lyrics",
            Self::Credits => "Credits",
            Self::AudioSpec => "Audio Spec",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtistTab {
    Overview,
    Albums,
    About,
}

impl ArtistTab {
    pub(crate) const ALL: [Self; 3] = [Self::Overview, Self::Albums, Self::About];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Albums => "Albums",
            Self::About => "About",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HomeFilter {
    All,
    Playlists,
    Albums,
    Artists,
}

impl HomeFilter {
    pub(crate) const ALL: [Self; 4] = [Self::All, Self::Playlists, Self::Albums, Self::Artists];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Playlists => "Playlists",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
        }
    }

    pub(crate) const fn shows_playlists(self) -> bool {
        matches!(self, Self::All | Self::Playlists)
    }

    pub(crate) const fn shows_albums(self) -> bool {
        matches!(self, Self::All | Self::Albums)
    }

    pub(crate) const fn shows_artists(self) -> bool {
        matches!(self, Self::All | Self::Artists)
    }
}

impl AppState {
    pub(crate) fn navigate(&mut self, next: Route) {
        if self.route == next {
            self.popover = None;
        } else {
            if self.history_stack.len() == HISTORY_LIMIT {
                self.history_stack.remove(0);
            }
            self.history_stack.push((self.route, self.selected));
            self.enter_route(next, 0);
        }
        self.focus = Focus::Main;
        self.load_route();
    }

    pub(crate) fn navigate_back(&mut self) -> bool {
        let Some((prev, selected)) = self.history_stack.pop() else {
            return false;
        };
        self.enter_route(prev, selected);
        self.load_route();
        true
    }

    /// Leaves a page entirely, e.g. after its playlist was deleted.
    pub(crate) fn forget_route(&mut self, gone: Route) {
        self.history_stack.retain(|(r, _)| *r != gone);
        if self.route == gone {
            let (back, selected) = self.history_stack.pop().unwrap_or((Route::Home, 0));
            self.enter_route(back, selected);
            self.load_route();
        }
    }

    fn enter_route(&mut self, route: Route, selected: usize) {
        self.route = route;
        self.selected = selected;
        self.popover = None;
        self.song_tab = SongTab::Lyrics;
        self.artist_tab = ArtistTab::Overview;
        self.page_filter.clear();
        self.library.detail = Detail::None;
        self.pending.detail = None;
    }

    pub(super) fn load_route(&mut self) {
        let detail = match self.route {
            Route::Home => {
                self.load_library_lists();
                None
            }
            Route::Albums => self.request_albums(),
            Route::AlbumDetail(id) => Some(self.request(Command::LoadAlbum { id })),
            Route::Artists => self.request_artists(),
            Route::ArtistDetail(id) => Some(self.request(Command::LoadArtist { id })),
            Route::Playlists => self.request_playlists(),
            Route::PlaylistDetail(id) => Some(self.request(Command::LoadPlaylist { id })),
            Route::SongDetail(id) => {
                self.dispatch(Command::LoadLyrics { track_id: id });
                Some(self.request(Command::LoadTrack { id }))
            }
            Route::History => Some(self.request(Command::LoadHistory {
                query: page_query(None),
            })),
            Route::Settings => {
                self.dispatch(Command::RefreshCacheUsage);
                None
            }
            Route::Search => None,
        };
        if matches!(
            self.route,
            Route::AlbumDetail(_) | Route::ArtistDetail(_) | Route::PlaylistDetail(_)
        ) {
            self.pending.detail = detail;
        }
    }

    pub(super) fn load_library_lists(&self) {
        self.request_albums();
        self.request_playlists();
        self.request_artists();
    }

    fn request_albums(&self) -> Option<RequestId> {
        if is_page_complete(self.library.albums_total, self.library.albums_cursor) {
            return None;
        }
        Some(self.request(Command::LoadAlbums {
            query: album_query(None),
        }))
    }

    fn request_artists(&self) -> Option<RequestId> {
        if is_page_complete(self.library.artists_total, self.library.artists_cursor) {
            return None;
        }
        Some(self.request(Command::LoadArtists {
            query: artist_query(None),
        }))
    }

    fn request_playlists(&self) -> Option<RequestId> {
        if is_page_complete(self.library.playlists_total, self.library.playlists_cursor) {
            return None;
        }
        Some(self.request(Command::LoadPlaylists {
            query: page_query(None),
        }))
    }
}
