use opentui::prelude::{Color, Theme, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThemeVariant {
    Dark,
    Light,
}

impl ThemeVariant {
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub(crate) const fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::Dark,
            ThemeMode::Light => Self::Light,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Dark => "terminal-dark",
            Self::Light => "terminal-light",
        }
    }

    pub(crate) const fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette::terminal_dark(),
            Self::Light => Palette::terminal_light(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    pub(crate) bg: Color,
    pub(crate) panel: Color,
    pub(crate) well: Color,
    pub(crate) line: Color,
    pub(crate) fg: Color,
    pub(crate) soft: Color,
    pub(crate) faint: Color,
    pub(crate) accent: Color,
    pub(crate) on_accent: Color,
    pub(crate) warn: Color,
    pub(crate) ok: Color,
    pub(crate) highlight_bg: Color,
}

impl Palette {
    pub(crate) const fn terminal_dark() -> Self {
        Self {
            bg: Color::rgb(0x0e, 0x0e, 0x0e),
            panel: Color::rgb(0x13, 0x13, 0x13),
            well: Color::rgb(0x1b, 0x1b, 0x1b),
            line: Color::rgb(0x2a, 0x2a, 0x2a),
            fg: Color::rgb(0xed, 0xed, 0xed),
            soft: Color::rgb(0xa8, 0xa8, 0xa8),
            faint: Color::rgb(0x8c, 0x8c, 0x8c),
            accent: Color::rgb(0x8e, 0xa5, 0xff),
            on_accent: Color::rgb(0x0e, 0x0e, 0x0e),
            warn: Color::rgb(0xff, 0x7a, 0x52),
            ok: Color::rgb(0x4c, 0xc3, 0x8a),
            highlight_bg: Color::rgb(0x24, 0x29, 0x38),
        }
    }

    pub(crate) const fn terminal_light() -> Self {
        Self {
            bg: Color::rgb(0xfa, 0xfa, 0xfa),
            panel: Color::rgb(0xff, 0xff, 0xff),
            well: Color::rgb(0xf0, 0xf0, 0xf0),
            line: Color::rgb(0xe2, 0xe2, 0xe2),
            fg: Color::rgb(0x11, 0x11, 0x11),
            soft: Color::rgb(0x52, 0x52, 0x52),
            faint: Color::rgb(0x73, 0x73, 0x73),
            accent: Color::rgb(0x31, 0x55, 0xf0),
            on_accent: Color::rgb(0xff, 0xff, 0xff),
            warn: Color::rgb(0xd9, 0x48, 0x1f),
            ok: Color::rgb(0x1b, 0x8a, 0x5a),
            highlight_bg: Color::rgb(0xe6, 0xec, 0xff),
        }
    }

    pub(crate) const fn to_opentui_theme(self) -> Theme {
        Theme {
            background: self.bg,
            surface: self.panel,
            foreground: self.fg,
            muted: self.faint,
            accent: self.accent,
            border: self.line,
            focus: self.accent,
            selection_bg: self.highlight_bg,
            selection_fg: self.fg,
            highlight_bg: self.highlight_bg,
            highlight_fg: self.accent,
            input_bg: self.well,
            input_focused_bg: self.well,
            cursor: self.accent,
            track: self.line,
            thumb: self.accent,
            success: self.ok,
            warning: self.warn,
            error: self.warn,
        }
    }
}
