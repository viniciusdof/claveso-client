use claveso_core::format as fmt;
use claveso_core::protocol::Playlist;
use rune::{El, col, row, text};

use crate::state::{AppState, HomeFilter, Route};
use crate::theme::{MONO_SM, RADIUS, TYPE_BODY_BOLD, TYPE_CAPTION, size, space};
use crate::widgets::{album_card, artist_card, chip, section_title, truncated_text};

const CARD_LIMIT: usize = 5;
const ARTIST_LIMIT: usize = 6;

pub(crate) fn view(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let filter = state.home_filter;
    let filters = [
        ("All", l.t("common.all"), HomeFilter::All),
        ("Playlists", l.t("common.playlists"), HomeFilter::Playlists),
        ("Albums", l.t("common.albums"), HomeFilter::Albums),
        ("Artists", l.t("common.artists"), HomeFilter::Artists),
    ]
    .into_iter()
    .fold(
        row().key("home-filters").gap(space::MD),
        |acc, (id, label, f)| {
            acc.child(chip(
                format!("filter-{id}"),
                label,
                f == filter,
                p,
                move |s: &mut AppState| s.home_filter = f,
            ))
        },
    );

    let mut out = col()
        .key("home-view")
        .w_full()
        .gap(space::XXL)
        .child(filters);
    if filter.shows_playlists() && !state.library.playlists.is_empty() {
        out = out.child(section_title(l.t("common.playlists"), p)).child(
            state.library.playlists.iter().take(CARD_LIMIT).fold(
                row()
                    .key("home-playlists-row")
                    .w_full()
                    .flex_wrap()
                    .gap(space::LG),
                |acc, pl| acc.child(playlist_card(state, pl)),
            ),
        );
    }
    if filter.shows_albums() && !state.library.albums.is_empty() {
        out = out.child(section_title(l.t("common.albums"), p)).child(
            state.library.albums.iter().take(CARD_LIMIT).fold(
                row()
                    .key("home-albums-row")
                    .w_full()
                    .flex_wrap()
                    .gap(space::LG),
                |acc, album| acc.child(album_card(state, "home-album", album)),
            ),
        );
    }
    if filter.shows_artists() && !state.library.artists.is_empty() {
        out = out.child(section_title(l.t("common.artists"), p)).child(
            state.library.artists.iter().take(ARTIST_LIMIT).fold(
                row()
                    .key("home-artists-row")
                    .w_full()
                    .flex_wrap()
                    .gap(space::XL),
                |acc, artist| acc.child(artist_card(state, "home-artist", artist)),
            ),
        );
    }
    out
}

fn playlist_card(state: &AppState, pl: &Playlist) -> El {
    let p = state.palette();
    let pl_id = pl.id;
    let count = pl.track_count.map_or_else(
        || state.locale().t("common.smart").to_string(),
        |c| c.to_string(),
    );
    col()
        .key(format!("home-pl-{pl_id}"))
        .role("button")
        .label(pl.name.clone())
        .w(size::CARD_COVER)
        .gap(space::SM)
        .on_press(move |s: &mut AppState| s.navigate(Route::PlaylistDetail(pl_id)))
        .child(
            col()
                .w_full()
                .h(size::CARD_COVER)
                .radius(RADIUS)
                .fill(p.well)
                .border(size::HAIRLINE, p.line)
                .padding(space::LG)
                .justify_end()
                .child(
                    text(fmt::initials(&pl.name))
                        .font(TYPE_CAPTION)
                        .color(p.faint),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .justify_between()
                .center_y()
                .child(truncated_text(pl.name.clone(), TYPE_BODY_BOLD, p.fg))
                .child(text(count).font(MONO_SM).color(p.faint)),
        )
}
