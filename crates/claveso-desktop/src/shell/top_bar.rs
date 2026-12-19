use claveso_core::{AuthState, ConnectStatus};
use rune::{El, el, icon, row, text, text_input};

use crate::icons;
use crate::state::{AppState, Popover, Route};
use crate::theme::{MONO_MD, MONO_SM, RADIUS, TYPE_BODY, size, space};
use claveso_core::format as fmt;

pub(super) fn top_bar(state: &AppState, trailing_inset: f32, compact: bool) -> El {
    let mut left = row()
        .key("top-left")
        .min_w(0.0)
        .gap(space::SM)
        .center_y()
        .child(home_button(state))
        .child(search_box(state, compact));
    if !state.history_stack.is_empty() {
        let p = state.palette();
        let back = state.locale().t("common.back").to_string();
        left = left.child(
            row()
                .key("top-back")
                .role("button")
                .label(back.clone())
                .h(size::ICON_BUTTON)
                .px(space::MD)
                .gap(space::XS)
                .radius(RADIUS)
                .center_y()
                .on_press(AppState::navigate_back)
                .child(icon(&icons::BACK, size::ICON_SM).color(p.faint))
                .child(text(back).font(MONO_SM).color(p.faint)),
        );
    }

    let trailing_pad = if trailing_inset > 0.0 {
        (trailing_inset - space::LG + space::MD).max(0.0)
    } else {
        0.0
    };
    row()
        .key("top-bar")
        .w_full()
        .h(size::BAR_H)
        .pr(trailing_pad)
        .window_drag()
        .center_y()
        .justify_between()
        .child(left)
        .child(top_right(state))
}

fn home_button(state: &AppState) -> El {
    let p = state.palette();
    let active = state.route == Route::Home;
    let fg = if active { p.fg } else { p.soft };
    let home = state.locale().t("common.home").to_string();
    row()
        .key("top-home")
        .role("button")
        .label(home.clone())
        .h(size::CONTROL)
        .px(space::LG)
        .gap(space::MD)
        .radius(RADIUS)
        .center_y()
        .fill(if active { p.well } else { p.bg })
        .on_press(|s: &mut AppState| s.navigate(Route::Home))
        .child(icon(&icons::HOME, size::ICON_MD).color(fg))
        .child(text(home).font(MONO_MD).color(fg))
}

fn search_box(state: &AppState, compact: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    if state.route == Route::Search {
        return text_input(&state.search_input, TYPE_BODY)
            .single_line()
            .key("search-input")
            .label(l.t("desktop.top.search_library"))
            .placeholder(l.t("common.search_placeholder"), p.faint)
            .color(p.fg)
            .w(if compact {
                size::SEARCH_W_SM
            } else {
                size::SEARCH_W
            })
            .py(space::MD)
            .px(space::LG)
            .radius(RADIUS)
            .fill(p.panel)
            .border(size::HAIRLINE, p.line)
            .on_edit(|s: &mut AppState| &mut s.search_input)
            .on_submit(|s: &mut AppState, _| s.submit_search());
    }
    row()
        .key("top-search")
        .role("button")
        .label(l.t("common.search"))
        .h(size::CONTROL)
        .px(space::LG)
        .gap(space::MD)
        .radius(RADIUS)
        .center_y()
        .on_press(|s: &mut AppState| s.navigate(Route::Search))
        .child(icon(&icons::SEARCH, size::ICON_MD).color(p.soft))
        .child(
            text(l.t("common.search").to_string())
                .font(MONO_MD)
                .color(p.soft),
        )
}

fn top_right(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let status_color = match state.snapshot.connect.status {
        ConnectStatus::Connected => p.ok,
        ConnectStatus::Connecting | ConnectStatus::Reconnecting => p.accent,
        ConnectStatus::Disconnected | ConnectStatus::Closed => p.faint,
    };
    let user_name = match &state.snapshot.auth {
        AuthState::SignedIn { user, .. } => user.username.clone(),
        AuthState::SigningIn { .. } => l.t("common.signing_in_short").to_string(),
        AuthState::SignedOut => l.t("common.sign_in_short").to_string(),
    };

    let mut right = row().key("top-right").gap(space::LG).center_y();
    // Connected is the steady state and signed out has no link; only a degraded link is worth the space.
    if matches!(state.snapshot.auth, AuthState::SignedIn { .. })
        && state.snapshot.connect.status != ConnectStatus::Connected
    {
        right = right.child(
            row()
                .gap(space::SM)
                .center_y()
                .child(icon(&icons::BROADCAST, size::ICON_SM).color(status_color))
                .child(
                    text(fmt::connect_status(l, state.snapshot.connect.status))
                        .font(MONO_SM)
                        .color(status_color),
                ),
        );
    }
    right.child(
        el().key("top-profile")
            .role("button")
            .label(l.t("common.profile"))
            .h(size::ICON_BUTTON_SM)
            .px(space::MD)
            .gap(space::SM)
            .radius(RADIUS)
            .center()
            .border(size::HAIRLINE, p.line)
            .on_press(|s: &mut AppState| s.toggle_popover(Popover::Profile))
            .child(text(user_name).font(MONO_MD).color(p.soft).truncate())
            .child(text("▾").font(MONO_SM).color(p.faint)),
    )
}
