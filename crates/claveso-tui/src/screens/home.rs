use claveso_core::AuthState;
use claveso_core::format as fmt;

use super::{Action, Row, ScreenView, Tabs};
use crate::state::{AppState, HomeFilter, Route};

const CARD_LIMIT: usize = 5;
const ARTIST_LIMIT: usize = 6;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let lib = &state.library;
    let l = state.snapshot.ui.locale();
    let subtitle = match &state.snapshot.auth {
        AuthState::SignedIn { user, .. } => l
            .t("common.welcome_back")
            .arg("name", &user.username)
            .to_string(),
        AuthState::SigningIn { .. } => l.t("common.signing_in_server").to_string(),
        AuthState::SignedOut => l.t("common.sign_in_to_browse").to_string(),
    };
    let mut out = ScreenView::new(l.t("common.home"), subtitle);
    out.tabs = Some(Tabs {
        labels: HomeFilter::ALL.iter().map(|f| f.label(l)).collect(),
        selected: HomeFilter::ALL
            .iter()
            .position(|f| *f == state.home_filter)
            .unwrap_or(0),
    });
    let filter = state.home_filter;
    if filter.shows_playlists() {
        out.rows
            .extend(lib.playlists.iter().take(CARD_LIMIT).map(|pl| {
                let count = pl.track_count.map_or_else(
                    || l.t("common.smart").to_string(),
                    |c| l.count("format.tracks", c).to_string(),
                );
                Row::new(
                    format!("{}  {}", l.t("common.playlist"), pl.name),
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
                    format!("{}  {}", l.t("common.album"), album.title),
                    fmt::artists(l, &album.artists),
                    Action::Go(Route::AlbumDetail(album.id)),
                )
            }));
    }
    if filter.shows_artists() {
        out.rows
            .extend(lib.artists.iter().take(ARTIST_LIMIT).map(|artist| {
                Row::new(
                    format!("{}  {}", l.t("common.artist"), artist.name),
                    "",
                    Action::Go(Route::ArtistDetail(artist.id)),
                )
            }));
    }
    out
}
