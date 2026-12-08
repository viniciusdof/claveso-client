use claveso_core::theme::Rgb;
pub(crate) use claveso_core::theme::ThemeVariant;
use opentui::prelude::{Color, Theme, ThemeMode};

pub(crate) const fn variant_from_mode(mode: ThemeMode) -> ThemeVariant {
    match mode {
        ThemeMode::Dark => ThemeVariant::Dark,
        ThemeMode::Light => ThemeVariant::Light,
    }
}

const fn color(rgb: Rgb) -> Color {
    Color::rgb(rgb.r, rgb.g, rgb.b)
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
    pub(crate) ok: Color,
    pub(crate) warn: Color,
}

impl Palette {
    pub(crate) const fn new(variant: ThemeVariant) -> Self {
        let t = variant.palette();
        Self {
            bg: color(t.bg),
            panel: color(t.panel),
            well: color(t.well),
            line: color(t.line),
            fg: color(t.fg),
            soft: color(t.soft),
            faint: color(t.faint),
            accent: color(t.accent),
            ok: color(t.ok),
            warn: color(t.warn),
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
            selection_bg: self.well,
            selection_fg: self.fg,
            highlight_bg: self.well,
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

/// Terminal cell sizes for the shell, mirroring the Rune `size` tokens.
pub(crate) mod metrics {
    pub(crate) const TOP_BAR_H: u32 = 3;
    pub(crate) const SIDEBAR_W: u32 = 26;
    pub(crate) const SEARCH_W: u32 = 36;
    pub(crate) const PLAYER_BAR_H: u32 = 4;
    pub(crate) const PROGRESS_MAX_W: u32 = 48;
    pub(crate) const TIME_W: u32 = 6;
    pub(crate) const OVERLAY_W: u32 = 68;
    pub(crate) const OVERLAY_LIST_H: u32 = 20;
    pub(crate) const OVERLAY_SIGN_IN_H: u32 = 17;
    pub(crate) const OVERLAY_PROMPT_H: u32 = 10;
    pub(crate) const INTRO_MAX_H: u32 = 6;
    pub(crate) const SIDEBAR_PLAYLIST_LIMIT: usize = 8;
}
