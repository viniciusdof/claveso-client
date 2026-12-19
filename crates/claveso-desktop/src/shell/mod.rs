mod player_bar;
mod sidebar;
mod top_bar;

use rune::{Cx, El, ScrollSpec, col, el, icon, row, text};

use crate::state::{AppState, Banner, Route};
use crate::theme::{RADIUS, TYPE_CAPTION, size, space};
use crate::{icons, overlays, screens};

pub(crate) fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let started = std::time::Instant::now();
    let out = build(state, cx);
    tracing::trace!(
        elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0,
        "shell view"
    );
    out
}

fn build(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = state.palette();
    cx.caption_color(p.soft);
    let insets = cx.chrome_insets();
    let (window_w, _) = cx.window_size();
    let compact = window_w < size::COMPACT_W;
    let right_col = col()
        .key("right-shell")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .gap(space::MD)
        .child(top_bar::top_bar(state, insets.trailing, compact))
        .child(main_pane(state, compact))
        .child(player_bar::player_bar(state, compact));

    let shell = row()
        .key("app-shell")
        .w_full()
        .h_full()
        .fill(p.bg)
        .padding(space::LG)
        .gap(space::MD)
        .child(sidebar::sidebar(state, insets.leading > 0.0))
        .child(right_col);

    match overlays::view(state) {
        Some(overlay) => shell.child(overlay),
        None => shell,
    }
}

fn main_pane(state: &AppState, compact: bool) -> El {
    let p = state.palette();
    let body = match state.route {
        Route::Home => screens::home::view(state),
        Route::Search => screens::search::view(state),
        Route::Albums => screens::library::albums(state),
        Route::Tracks => screens::tracks::view(state),
        Route::Artists => screens::library::artists(state),
        Route::Playlists => screens::library::playlists(state),
        Route::Favorites => screens::favorites::view(state),
        Route::History => screens::library::history(state),
        Route::AlbumDetail(id) => screens::album::view(state, id, compact),
        Route::ArtistDetail(id) => screens::artist::view(state, id),
        Route::PlaylistDetail(id) => screens::playlist::view(state, id),
        Route::SongDetail(id) => screens::song::view(state, id),
        Route::Settings => screens::settings::view(state),
    };

    let mut pane = col()
        .key("main-pane")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .fill(p.panel)
        .border(size::HAIRLINE, p.line)
        .radius(RADIUS)
        .padding(space::X3)
        .gap(space::XL);
    if let Some(banner) = &state.banner {
        pane = pane.child(banner_view(state, banner));
    }
    if matches!(state.route, Route::AlbumDetail(_) | Route::Tracks) {
        pane.child(body.grow(1.0).shrink().min_h(0.0))
    } else {
        pane.child(
            body.scroll(ScrollSpec::default())
                .grow(1.0)
                .shrink()
                .min_h(0.0),
        )
    }
}

fn banner_view(state: &AppState, banner: &Banner) -> El {
    let p = state.palette();
    let (message, tone) = match banner {
        Banner::Info(msg) => (msg, p.ok),
        Banner::Error(msg) => (msg, p.warn),
    };
    row()
        .key("status-banner")
        .w_full()
        .px(space::LG)
        .py(space::MD)
        .border_sides([size::STROKE, 0.0, 0.0, 0.0], tone)
        .justify_between()
        .center_y()
        .child(text(message.clone()).font(TYPE_CAPTION).color(tone))
        .child(
            el().key("dismiss-banner")
                .role("button")
                .label(state.locale().t("common.dismiss"))
                .on_press(|s: &mut AppState| s.banner = None)
                .child(icon(&icons::CLOSE, size::ICON_SM).color(p.faint)),
        )
}
