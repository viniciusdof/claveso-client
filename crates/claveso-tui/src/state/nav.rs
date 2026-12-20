use claveso_core::i18n::Locale;
use claveso_core::protocol::{AlbumSort, Id};
use claveso_core::{
    Command, LibraryFilter, RequestId, album_query, artist_query, page_query, tracks_query,
};

use super::{AppState, Detail, Focus, Modal};

const HISTORY_LIMIT: usize = 32;
const SORT_CYCLE: [AlbumSort; 4] = [
    AlbumSort::Title,
    AlbumSort::Artist,
    AlbumSort::ReleaseDate,
    AlbumSort::Added,
];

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
    Tracks,
    Favorites,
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

    pub(crate) fn label(self, l: Locale) -> String {
        let label = match self {
            Self::Lyrics => l.t("common.lyrics"),
            Self::Credits => l.t("common.credits"),
            Self::AudioSpec => l.t("common.audio_spec"),
        };
        label.into()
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

    pub(crate) fn label(self, l: Locale) -> String {
        let label = match self {
            Self::Overview => l.t("common.overview"),
            Self::Albums => l.t("common.albums"),
            Self::About => l.t("common.about"),
        };
        label.into()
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

    pub(crate) fn label(self, l: Locale) -> String {
        let label = match self {
            Self::All => l.t("common.all"),
            Self::Playlists => l.t("common.playlists"),
            Self::Albums => l.t("common.albums"),
            Self::Artists => l.t("common.artists"),
        };
        label.into()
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

    /// Leaves a detail whose item disappeared on the server.
    pub(super) fn leave_missing_detail(&mut self, gone: Route, fallback: Route) {
        self.history_stack.retain(|(r, _)| *r != gone);
        self.enter_route(fallback, 0);
        self.load_route();
    }

    fn enter_route(&mut self, route: Route, selected: usize) {
        self.route = route;
        self.selected = selected;
        self.popover = None;
        self.song_tab = SongTab::Lyrics;
        self.artist_tab = ArtistTab::Overview;
        self.page_filter.clear();
        self.library.detail = Detail::None;
        self.library.similar_artists = super::RelatedSection::default();
        self.library.top_tracks = super::RelatedSection::default();
        self.library.similar_tracks = super::RelatedSection::default();
        self.pending.detail = None;
        for id in [
            self.pending.similar_artists.take(),
            self.pending.top_tracks.take(),
            self.pending.similar_tracks.take(),
        ]
        .into_iter()
        .flatten()
        {
            self.pending.discarded_related.push(id);
        }
        if self.pending.discarded_related.len() > 32 {
            let overflow = self.pending.discarded_related.len() - 32;
            self.pending.discarded_related.drain(..overflow);
        }
        self.dispatch(Command::DiscardRelated);
    }

    pub(super) fn load_route(&mut self) {
        self.reset_list_cursors_for_route();
        let detail = match self.route {
            Route::Home => {
                self.load_library_lists();
                None
            }
            Route::Albums => Some(self.request_albums()),
            Route::AlbumDetail(id) => Some(self.request(Command::LoadAlbum { id })),
            Route::Artists => Some(self.request_artists()),
            Route::ArtistDetail(id) => {
                self.pending.top_tracks =
                    Some(self.request(Command::LoadArtistTopTracks { artist_id: id }));
                self.pending.similar_artists =
                    Some(self.request(Command::LoadSimilarArtists { artist_id: id }));
                Some(self.request(Command::LoadArtist { id }))
            }
            Route::Playlists => Some(self.request(Command::LoadPlaylists {
                query: page_query(None),
            })),
            Route::PlaylistDetail(id) => Some(self.request(Command::LoadPlaylist { id })),
            Route::SongDetail(id) => {
                self.dispatch(Command::LoadLyrics { track_id: id });
                self.pending.similar_tracks =
                    Some(self.request(Command::LoadSimilarTracks { track_id: id }));
                Some(self.request(Command::LoadTrack { id }))
            }
            Route::History => Some(self.request(Command::LoadHistory {
                query: page_query(None),
            })),
            Route::Tracks => Some(self.request_tracks()),
            Route::Favorites => Some(self.request_favorites()),
            Route::Settings => {
                self.dispatch(Command::RefreshCacheUsage);
                None
            }
            Route::Search => None,
        };
        if matches!(
            self.route,
            Route::AlbumDetail(_)
                | Route::ArtistDetail(_)
                | Route::PlaylistDetail(_)
                | Route::SongDetail(_)
        ) {
            self.pending.detail = detail;
        }
    }

    fn reset_list_cursors_for_route(&mut self) {
        match self.route {
            Route::Home => {
                self.library.albums_cursor = 0;
                self.library.artists_cursor = 0;
                self.library.playlists_cursor = 0;
                self.library.tracks_cursor = 0;
                self.library.favorites_cursor = 0;
            }
            Route::Albums => self.library.albums_cursor = 0,
            Route::Artists => self.library.artists_cursor = 0,
            Route::Tracks => self.library.tracks_cursor = 0,
            Route::Playlists => self.library.playlists_cursor = 0,
            Route::Favorites => self.library.favorites_cursor = 0,
            Route::History => self.library.history_cursor = 0,
            _ => {}
        }
    }

    pub(super) fn load_library_lists(&self) {
        self.request_albums();
        self.request_playlists();
        self.request_artists();
        self.request_tracks();
        self.request_favorites();
    }

    pub(crate) fn maybe_load_more_tracks(&mut self) {
        if self.tracks_loading || self.library.tracks_total <= self.library.tracks_cursor {
            return;
        }
        if self.selected + 3 < self.library.tracks.len() {
            return;
        }
        self.tracks_loading = true;
        self.dispatch(Command::LoadTracks {
            query: tracks_query(&self.library.filter, Some(self.library.tracks_cursor)),
        });
    }

    fn request_albums(&self) -> RequestId {
        self.request(Command::LoadAlbums {
            query: album_query(&self.library.filter, None),
        })
    }

    fn request_artists(&self) -> RequestId {
        self.request(Command::LoadArtists {
            query: artist_query(&self.library.filter, None),
        })
    }

    fn request_playlists(&self) -> RequestId {
        self.request(Command::LoadPlaylists {
            query: page_query(None),
        })
    }

    fn request_tracks(&self) -> RequestId {
        self.request(Command::LoadTracks {
            query: tracks_query(&self.library.filter, None),
        })
    }

    fn request_favorites(&self) -> RequestId {
        self.request(Command::LoadFavorites {
            query: page_query(None),
        })
    }

    pub(crate) fn toggle_favorites_only(&mut self) {
        self.library.filter.favorites_only = !self.library.filter.favorites_only;
        self.reload_album_lists();
    }

    pub(crate) fn cycle_album_sort(&mut self) {
        self.library.filter.sort = next_album_sort(self.library.filter.sort);
        self.reload_album_lists();
    }

    pub(crate) fn open_library_filters(&mut self) {
        self.open_modal(Modal::Filters);
    }

    pub(crate) fn open_genres(&mut self) {
        self.open_modal(Modal::Genres);
        self.dispatch(Command::LoadGenres);
    }

    pub(crate) fn apply_genre(&mut self, genre: Option<String>) {
        self.library.filter.genre = genre;
        self.reload_album_lists();
        self.close_overlay();
    }

    pub(crate) fn apply_library_filters(&mut self, value: &str) {
        let parsed = LibraryFilter::parse(value);
        self.library.filter.genre = parsed.genre;
        self.library.filter.year = parsed.year;
        self.library.filter.compilation = parsed.compilation;
        self.reload_album_lists();
        self.close_overlay();
    }

    fn reload_album_lists(&mut self) {
        self.library.albums.clear();
        self.library.albums_total = 0;
        self.library.albums_cursor = 0;
        self.library.artists.clear();
        self.library.artists_total = 0;
        self.library.artists_cursor = 0;
        self.library.tracks.clear();
        self.library.tracks_total = 0;
        self.library.tracks_cursor = 0;
        self.request_albums();
        self.request_artists();
        self.request_tracks();
    }
}

fn next_album_sort(sort: AlbumSort) -> AlbumSort {
    let index = SORT_CYCLE
        .iter()
        .position(|current| *current == sort)
        .map_or(0, |index| (index + 1) % SORT_CYCLE.len());
    SORT_CYCLE[index]
}
