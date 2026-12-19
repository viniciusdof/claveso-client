use rune::{
    Align, Color, Drag, El, ScrollSpec, Side, TextEdit, Tx, col, el, icon, row, text, text_input,
};

use crate::icons;
use crate::state::AppState;
use crate::theme::{MONO_SM, Palette, RADIUS, TYPE_BODY, TYPE_SECTION, size, space};

pub(crate) fn popover_frame(
    name: &'static str,
    trigger: &'static str,
    side: Side,
    align: Align,
    width: f32,
    p: Palette,
) -> El {
    // Triggers sit centered in their bar, so clear the rest of the bar before the gap.
    let bar = if matches!(side, Side::Top) {
        size::PLAYER_BAR_H
    } else {
        size::BAR_H
    };
    let button = if matches!(side, Side::Top) {
        size::ICON_BUTTON
    } else {
        size::ICON_BUTTON_SM
    };
    let gap = (bar - button) / 2.0 + space::MD;
    col()
        .key(format!("{name}-popover"))
        .w(width)
        .padding(space::XL)
        .gap(space::MD)
        .radius(RADIUS)
        .fill(p.panel)
        .border(size::HAIRLINE, p.fg)
        .shadow(20.0, 40.0, p.bg.alpha(0.4))
        .anchored(trigger, side, align, gap)
        .anchored_margin(space::LG)
}

pub(crate) fn popover_header(state: &AppState, name: &'static str, title: impl Into<String>) -> El {
    let p = state.palette();
    row()
        .w_full()
        .justify_between()
        .center_y()
        .child(text(title.into()).font(MONO_SM).color(p.soft))
        .child(
            el().key(format!("{name}-close"))
                .role("button")
                .label(state.locale().t("common.close"))
                .on_press(|s: &mut AppState| s.popover = None)
                .child(icon(&icons::CLOSE, size::ICON_SM).color(p.faint)),
        )
}

pub(crate) fn popover_list(items: El) -> El {
    items
        .w_full()
        .max_h(size::POPOVER_LIST_MAX_H)
        .scroll(ScrollSpec::default())
}

pub(crate) fn modal_frame(key: &'static str, title: impl Into<String>, p: Palette) -> El {
    col()
        .key(key)
        .w(size::MODAL_W)
        .padding(space::X3)
        .gap(space::LG)
        .radius(RADIUS)
        .fill(p.panel)
        .border(size::HAIRLINE, p.fg)
        .shadow(30.0, 60.0, p.bg.alpha(0.4))
        .child(text(title.into()).font(TYPE_SECTION).color(p.fg))
}

pub(crate) fn text_field(
    edit: &TextEdit,
    key: &'static str,
    label: impl Into<String>,
    placeholder: impl Into<String>,
    p: Palette,
) -> El {
    text_input(edit, TYPE_BODY)
        .single_line()
        .key(key)
        .label(label)
        .placeholder(placeholder, p.faint)
        .color(p.fg)
        .py(space::MD)
        .px(space::LG)
        .radius(RADIUS)
        .fill(p.panel)
        .border(size::HAIRLINE, p.line)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "clamped ratio in 0..=1 mapped to finite track milliseconds or 0..=100 volume"
)]
pub(crate) fn ratio_to_u64(ratio: f32, max: u64) -> u64 {
    (f64::from(ratio.clamp(0.0, 1.0)) * (max as f64)).round() as u64
}

pub(crate) fn slider(
    key: &'static str,
    label: impl Into<String>,
    ratio: f32,
    p: Palette,
    on_drag: impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static,
) -> El {
    let filled = ratio.clamp(0.0, 1.0).max(0.0001);
    let rest = (1.0 - filled).max(0.0001);
    let track = |grow: f32, color: Color| {
        el().grow(grow)
            .min_w(0.0)
            .h(size::SLIDER_TRACK)
            .radius(RADIUS)
            .fill(color)
    };
    row()
        .key(key)
        .role("slider")
        .label(label)
        .grow(1.0)
        .min_w(0.0)
        .h(space::XXL)
        .center_y()
        .on_drag(on_drag)
        .child(track(filled, p.accent))
        .child(
            el().size(size::SLIDER_THUMB, size::SLIDER_THUMB)
                .radius(RADIUS)
                .fill(p.fg)
                .border(size::STROKE, p.accent),
        )
        .child(track(rest, p.line))
}
