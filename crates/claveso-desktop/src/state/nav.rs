use claveso_core::protocol::Id;
use claveso_core::{Command, RequestId, album_query, artist_query, page_query, tracks_query};
use rune::TextEdit;

use super::AppState;

const HISTORY_LIMIT: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Home,
    Search,
    Albums,
    AlbumDetail(Id),
    Tracks,
    Artists,
    ArtistDetail(Id),
    Playlists,
    PlaylistDetail(Id),
    Favorites,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtistTab {
    Overview,
    Albums,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HomeFilter {
    All,
    Playlists,
    Albums,
    Artists,
}

impl HomeFilter {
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
            self.history_stack.push(self.route);
            self.enter_route(next);
        }
        self.load_route();
    }

    pub(crate) fn navigate_back(&mut self) {
        if let Some(prev) = self.history_stack.pop() {
            self.enter_route(prev);
            self.load_route();
        }
    }

    /// Leaves the current page entirely, e.g. after its playlist was deleted.
    pub(crate) fn forget_route(&mut self, gone: Route) {
        self.history_stack.retain(|r| *r != gone);
        if self.route == gone {
            let back = self.history_stack.pop().unwrap_or(Route::Home);
            self.enter_route(back);
            self.load_route();
        }
    }

    /// Leaves a detail whose item disappeared on the server.
    pub(super) fn leave_missing_detail(&mut self, gone: Route, fallback: Route) {
        self.history_stack.retain(|r| *r != gone);
        self.enter_route(fallback);
        self.load_route();
    }

    fn enter_route(&mut self, route: Route) {
        self.route = route;
        self.popover = None;
        self.song_tab = SongTab::Lyrics;
        self.artist_tab = ArtistTab::Overview;
        self.page_filter = TextEdit::default();
        self.library.detail = super::Detail::None;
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
                self.ensure_list_covers();
                None
            }
            Route::Albums => {
                self.ensure_list_covers();
                self.request_albums()
            }
            Route::AlbumDetail(id) => self.request(Command::LoadAlbum { id }),
            Route::Tracks => self.request_tracks(),
            Route::Artists => {
                self.ensure_list_covers();
                self.request_artists()
            }
            Route::ArtistDetail(id) => {
                self.pending.top_tracks =
                    self.request(Command::LoadArtistTopTracks { artist_id: id });
                self.pending.similar_artists =
                    self.request(Command::LoadSimilarArtists { artist_id: id });
                self.request(Command::LoadArtist { id })
            }
            Route::Playlists => self.request(Command::LoadPlaylists {
                query: page_query(None),
            }),
            Route::PlaylistDetail(id) => self.request(Command::LoadPlaylist { id }),
            Route::Favorites => self.request_favorites(),
            Route::SongDetail(id) => {
                self.dispatch(Command::LoadLyrics { track_id: id });
                self.pending.similar_tracks =
                    self.request(Command::LoadSimilarTracks { track_id: id });
                self.request(Command::LoadTrack { id })
            }
            Route::History => self.request(Command::LoadHistory {
                query: page_query(None),
            }),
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

    fn request_albums(&self) -> Option<RequestId> {
        self.request(Command::LoadAlbums {
            query: album_query(&self.library.filter, None),
        })
    }

    fn request_artists(&self) -> Option<RequestId> {
        self.request(Command::LoadArtists {
            query: artist_query(&self.library.filter, None),
        })
    }

    pub(super) fn request_tracks(&self) -> Option<RequestId> {
        self.request(Command::LoadTracks {
            query: tracks_query(&self.library.filter, None),
        })
    }

    fn request_favorites(&self) -> Option<RequestId> {
        self.request(Command::LoadFavorites {
            query: page_query(None),
        })
    }

    fn request_playlists(&self) -> Option<RequestId> {
        self.request(Command::LoadPlaylists {
            query: page_query(None),
        })
    }
}
