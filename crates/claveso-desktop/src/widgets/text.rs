use rune::{Color, El, TextStyle, el, text};

use crate::state::AppState;
use crate::theme::{Palette, TYPE_BODY, TYPE_HERO, TYPE_SECTION, size};

pub(crate) fn truncated_text(label: impl Into<String>, font: TextStyle, color: Color) -> El {
    let s = label.into();
    text(s.clone())
        .font(font)
        .color(color)
        .truncate()
        .help_when_truncated(s)
}

pub(crate) fn link_text(
    key: impl rune::IntoMemoKey,
    label: impl Into<String>,
    font: TextStyle,
    color: Color,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label = label.into();
    el().key(key)
        .role("link")
        .label(label.clone())
        .min_w(0.0)
        .on_press(on_press)
        .child(truncated_text(label, font, color))
}

pub(crate) fn page_title(label: impl Into<String>, p: Palette) -> El {
    text(label.into()).font(TYPE_HERO).color(p.fg)
}

pub(crate) fn section_title(label: impl Into<String>, p: Palette) -> El {
    text(label.into()).font(TYPE_SECTION).color(p.fg)
}

pub(crate) fn placeholder_text(label: impl Into<String>, p: Palette) -> El {
    text(label.into()).font(TYPE_BODY).color(p.faint)
}

pub(crate) fn divider(p: Palette) -> El {
    el().w_full().h(size::HAIRLINE).fill(p.line)
}
