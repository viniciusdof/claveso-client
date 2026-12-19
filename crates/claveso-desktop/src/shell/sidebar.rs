use claveso_core::format as fmt;
use rune::{El, Icon, col, el, icon, row, spacer, text};

use crate::icons;
use crate::state::{AppState, Route};
use crate::theme::{MONO_MD, MONO_SM, RADIUS, size, space};
use crate::widgets::truncated_text;

const SIDEBAR_PLAYLIST_LIMIT: usize = 8;

pub(super) fn sidebar(state: &AppState, traffic_lights: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    let mut header = row()
        .key("sidebar-header")
        .h(size::BAR_H)
        .px(space::MD)
        .center_y()
        .justify_between()
        .child(
            row()
                .gap(space::MD)
                .center_y()
                .child(icon(&icons::LIBRARY, size::ICON_MD).color(p.soft))
                .child(text("claveso").font(MONO_MD).color(p.fg)),
        )
        .child(
            el().key("sidebar-new-playlist")
                .role("button")
                .label(l.t("common.new_playlist"))
                .help(l.t("common.new_playlist"))
                .px(space::SM)
                .py(space::XXS)
                .radius(RADIUS)
                .center()
                .on_press(|s: &mut AppState| s.start_new_playlist(Vec::new()))
                .child(icon(&icons::PLUS, size::ICON_SM).color(p.faint)),
        );
    if !traffic_lights {
        header = header.window_drag();
    }

    let mut nav = col()
        .key("sidebar-nav")
        .gap(space::XXS)
        .child(playlists_header(state));
    if state.playlists_expanded {
        nav = nav.child(playlists(state));
    }
    let nav = nav.child(library_links(state));

    let quality = fmt::audio_quality(l, &state.snapshot.playback.audio_quality);
    let footer = col()
        .key("sidebar-stream-meta")
        .padding(space::MD)
        .gap(space::XS)
        .child(
            row()
                .gap(space::SM)
                .center_y()
                .child(text("●").font(MONO_SM).color(p.accent))
                .child(text(quality).font(MONO_SM).color(p.soft)),
        )
        .child(
            text(format!(
                "ReplayGain {}",
                fmt::replay_gain_mode(l, state.snapshot.playback.replay_gain_mode)
            ))
            .font(MONO_SM)
            .color(p.faint),
        );

    let mut column = col()
        .key("left-sidebar")
        .w(size::SIDEBAR_W)
        .h_full()
        .px(space::XS)
        .gap(space::MD);
    if traffic_lights {
        column = column.child(
            el().key("sidebar-titlebar")
                .w_full()
                .h(size::BAR_H)
                .window_drag(),
        );
    }
    column
        .child(header)
        .child(nav)
        .child(spacer())
        .child(footer)
}

fn playlists_header(state: &AppState) -> El {
    let p = state.palette();
    let title = state.locale().t("common.playlists").to_string();
    row()
        .key("nav-playlists")
        .role("button")
        .label(title.clone())
        .h(size::NAV_ROW)
        .px(space::MD)
        .radius(RADIUS)
        .center_y()
        .justify_between()
        .fill(if state.route == Route::Playlists {
            p.well
        } else {
            p.bg
        })
        .on_press(|s: &mut AppState| {
            if s.route == Route::Playlists {
                s.playlists_expanded = !s.playlists_expanded;
            } else {
                s.navigate(Route::Playlists);
            }
        })
        .child(
            row()
                .gap(space::MD)
                .center_y()
                .child(
                    icon(
                        if state.playlists_expanded {
                            &icons::CARET_DOWN
                        } else {
                            &icons::CARET_RIGHT
                        },
                        size::ICON_XS,
                    )
                    .color(p.soft),
                )
                .child(icon(&icons::PLAYLISTS, size::ICON_MD).color(p.fg))
                .child(text(title).font(MONO_MD).color(p.fg)),
        )
        .child(
            text(state.library.playlists_total.to_string())
                .font(MONO_SM)
                .color(p.faint),
        )
}

fn playlists(state: &AppState) -> El {
    let p = state.palette();
    let mut sub = col().key("sidebar-playlists").px(space::LG).gap(space::XXS);
    for pl in state.library.playlists.iter().take(SIDEBAR_PLAYLIST_LIMIT) {
        let pl_id = pl.id;
        let active = state.route == Route::PlaylistDetail(pl_id);
        let count = pl
            .track_count
            .map_or_else(|| "·".to_owned(), |c| c.to_string());
        sub = sub.child(
            row()
                .key(format!("sidebar-pl-{pl_id}"))
                .role("button")
                .label(pl.name.clone())
                .h(size::NAV_SUB_ROW)
                .px(space::MD)
                .gap(space::MD)
                .radius(RADIUS)
                .center_y()
                .justify_between()
                .fill(if active { p.well } else { p.bg })
                .on_press(move |s: &mut AppState| s.navigate(Route::PlaylistDetail(pl_id)))
                .child(truncated_text(
                    pl.name.clone(),
                    MONO_SM,
                    if active { p.fg } else { p.soft },
                ))
                .child(text(count).font(MONO_SM).color(p.faint)),
        );
    }
    sub
}

fn library_links(state: &AppState) -> El {
    let l = state.locale();
    col()
        .key("sidebar-library-links")
        .gap(space::XXS)
        .child(nav_item(
            state,
            "nav-albums",
            &icons::ALBUMS,
            l.t("common.albums").to_string(),
            Some(state.library.albums_total),
            Route::Albums,
        ))
        .child(nav_item(
            state,
            "nav-tracks",
            &icons::TRACKS,
            l.t("common.tracks").to_string(),
            Some(state.library.tracks_total),
            Route::Tracks,
        ))
        .child(nav_item(
            state,
            "nav-artists",
            &icons::ARTISTS,
            l.t("common.artists").to_string(),
            Some(state.library.artists_total),
            Route::Artists,
        ))
        .child(nav_item(
            state,
            "nav-favorites",
            &icons::FAVORITES,
            l.t("common.favorites").to_string(),
            Some(state.library.favorites_total),
            Route::Favorites,
        ))
        .child(nav_item(
            state,
            "nav-history",
            &icons::HISTORY,
            l.t("common.history").to_string(),
            None,
            Route::History,
        ))
}

fn nav_item(
    state: &AppState,
    key: &'static str,
    glyph: &'static Icon,
    label: String,
    count: Option<i64>,
    route: Route,
) -> El {
    let p = state.palette();
    let active = state.route == route;
    let fg = if active { p.fg } else { p.soft };
    let mut item = row()
        .key(key)
        .role("button")
        .label(label.clone())
        .h(size::NAV_ROW)
        .px(space::MD)
        .radius(RADIUS)
        .center_y()
        .justify_between()
        .fill(if active { p.well } else { p.bg })
        .on_press(move |s: &mut AppState| s.navigate(route))
        .child(
            row()
                .gap(space::MD)
                .center_y()
                .child(icon(glyph, size::ICON_MD).color(fg))
                .child(text(label).font(MONO_MD).color(fg)),
        );
    if let Some(count) = count {
        item = item.child(text(count.to_string()).font(MONO_SM).color(p.faint));
    }
    item
}
