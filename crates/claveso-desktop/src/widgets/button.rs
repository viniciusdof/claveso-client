use claveso_core::Command;
use claveso_core::protocol::{FavoriteKind, Id};
use rune::{El, Icon, el, icon, row, text};

use crate::icons;
use crate::state::AppState;
use crate::theme::{
    MONO_SM, Palette, RADIUS, TYPE_BODY, TYPE_BODY_BOLD, TYPE_CAPTION, size, space,
};

pub(crate) fn icon_button(
    key: impl rune::IntoMemoKey,
    label: impl Into<String>,
    glyph: &'static Icon,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label = label.into();
    el().key(key)
        .role("button")
        .label(label.clone())
        .help(label)
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .radius(RADIUS)
        .center()
        .border(size::HAIRLINE, p.line)
        .on_press(on_press)
        .child(icon(glyph, size::ICON_MD).color(p.soft))
}

pub(crate) fn favorite_button(
    key: impl rune::IntoMemoKey,
    kind: FavoriteKind,
    id: Id,
    favorite: bool,
    state: &AppState,
) -> El {
    let l = state.locale();
    icon_button(
        key,
        if favorite {
            l.t("common.unfavorite")
        } else {
            l.t("common.favorite")
        },
        if favorite {
            &icons::STAR_FILLED
        } else {
            &icons::STAR
        },
        state.palette(),
        move |s: &mut AppState| {
            s.dispatch(Command::SetFavorite {
                kind,
                id,
                favorite: !favorite,
            });
        },
    )
}

pub(crate) fn primary_button(
    key: &'static str,
    label: impl Into<String>,
    glyph: Option<&'static Icon>,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let mut content = row().gap(space::SM).center_y();
    if let Some(glyph) = glyph {
        content = content.child(icon(glyph, size::ICON_SM).color(p.bg));
    }
    let label = label.into();
    el().key(key)
        .role("button")
        .label(label.clone())
        .h(size::CONTROL)
        .px(space::XL)
        .radius(RADIUS)
        .center()
        .fill(p.fg)
        .border(size::HAIRLINE, p.fg)
        .on_press(on_press)
        .child(content.child(text(label).font(TYPE_BODY_BOLD).color(p.bg)))
}

pub(crate) fn secondary_button(
    key: &'static str,
    label: impl Into<String>,
    glyph: Option<&'static Icon>,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let mut content = row().gap(space::SM).center_y();
    if let Some(glyph) = glyph {
        content = content.child(icon(glyph, size::ICON_SM).color(p.fg));
    }
    let label = label.into();
    el().key(key)
        .role("button")
        .label(label.clone())
        .h(size::CONTROL)
        .px(space::XL)
        .radius(RADIUS)
        .center()
        .border(size::HAIRLINE, p.line)
        .on_press(on_press)
        .child(content.child(text(label).font(TYPE_BODY).color(p.fg)))
}

pub(crate) fn danger_button(
    key: &'static str,
    label: impl Into<String>,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label = label.into();
    el().key(key)
        .role("button")
        .label(label.clone())
        .h(size::CONTROL)
        .px(space::XL)
        .radius(RADIUS)
        .center()
        .border(size::HAIRLINE, p.warn)
        .on_press(on_press)
        .child(text(label).font(TYPE_BODY_BOLD).color(p.warn))
}

pub(crate) fn chip(
    key: impl rune::IntoMemoKey,
    label: impl Into<String>,
    active: bool,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label = label.into();
    el().key(key)
        .role("button")
        .label(label.clone())
        .px(space::LG)
        .py(space::SM)
        .radius(RADIUS)
        .border(size::HAIRLINE, if active { p.accent } else { p.line })
        .on_press(on_press)
        .child(
            text(label)
                .font(MONO_SM)
                .color(if active { p.accent } else { p.soft }),
        )
}

pub(crate) fn tab(
    key: impl rune::IntoMemoKey,
    label: impl Into<String>,
    active: bool,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label = label.into();
    el().key(key)
        .role("button")
        .label(label.clone())
        .px(space::LG)
        .py(space::MD)
        .radius(RADIUS)
        .fill(if active { p.well } else { p.panel })
        .on_press(on_press)
        .child(
            text(label)
                .font(if active { TYPE_BODY_BOLD } else { TYPE_BODY })
                .color(if active { p.fg } else { p.soft }),
        )
}

pub(crate) fn tab_strip(key: &'static str, tabs: impl IntoIterator<Item = El>, p: Palette) -> El {
    tabs.into_iter().fold(
        row()
            .key(key)
            .w_full()
            .gap(space::SM)
            .border_sides([0.0, 0.0, size::HAIRLINE, 0.0], p.line),
        El::child,
    )
}

pub(crate) struct MenuItem {
    pub(crate) key: &'static str,
    pub(crate) label: String,
    pub(crate) glyph: &'static Icon,
    pub(crate) trailing: Option<String>,
    pub(crate) danger: bool,
    pub(crate) active: bool,
}

pub(crate) fn menu_row(
    item: MenuItem,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let fg = if item.danger { p.warn } else { p.fg };
    let mut out = row()
        .key(item.key)
        .role("button")
        .label(item.label.clone())
        .w_full()
        .px(space::MD)
        .py(space::MD)
        .gap(space::MD)
        .radius(RADIUS)
        .center_y()
        .justify_between()
        .fill(if item.active { p.well } else { p.panel })
        .on_press(on_press)
        .child(
            row()
                .gap(space::MD)
                .center_y()
                .child(icon(item.glyph, size::ICON_SM).color(fg))
                .child(crate::widgets::truncated_text(item.label, TYPE_CAPTION, fg)),
        );
    if let Some(trailing) = item.trailing {
        out = out.child(text(trailing).font(MONO_SM).color(p.faint));
    }
    out
}
