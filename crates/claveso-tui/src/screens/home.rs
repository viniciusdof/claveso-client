use claveso_core::AuthState;
use claveso_core::format as fmt;

use super::{Action, Row, ScreenView, Tabs};
use crate::state::{AppState, HomeFilter, Route};

const CARD_LIMIT: usize = 5;
const ARTIST_LIMIT: usize = 6;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let lib = &state.library;
    let subtitle = match &state.snapshot.auth {
        AuthState::SignedIn { user, .. } => format!("Welcome back, {}", user.username),
        AuthState::SigningIn { .. } => "Signing in to server...".to_owned(),
        AuthState::SignedOut => "Sign in to browse and stream your Claveso library".to_owned(),
    };
    let mut out = ScreenView::new("Home", subtitle);
    out.tabs = Some(Tabs {
        labels: HomeFilter::ALL.iter().map(|f| f.label()).collect(),
        selected: HomeFilter::ALL
            .iter()
            .position(|f| *f == state.home_filter)
            .unwrap_or(0),
    });
    let filter = state.home_filter;
    if filter.shows_playlists() {
        out.rows
            .extend(lib.playlists.iter().take(CARD_LIMIT).map(|pl| {
                let count = pl
                    .track_count
                    .map_or_else(|| "Smart".to_owned(), |c| fmt::plural(c, "track"));
                Row::new(
                    format!("Playlist  {}", pl.name),
                    count,
                    Action::Go(Route::PlaylistDetail(pl.id)),
                )
                .playlist(pl.id)
            }));
    }
    if filter.shows_albums() {
        out.rows
            .extend(lib.albums.iter().take(CARD_LIMIT).map(|album| {
                Row::new(
                    format!("Album  {}", album.title),
                    fmt::artists(&album.artists),
                    Action::Go(Route::AlbumDetail(album.id)),
                )
            }));
    }
    if filter.shows_artists() {
        out.rows
            .extend(lib.artists.iter().take(ARTIST_LIMIT).map(|artist| {
                Row::new(
                    format!("Artist  {}", artist.name),
                    "",
                    Action::Go(Route::ArtistDetail(artist.id)),
                )
            }));
    }
    out
}
