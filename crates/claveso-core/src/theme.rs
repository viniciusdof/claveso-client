//! Semantic color tokens shared by every frontend, aligned with `claveso-server` terminal themes.

use serde::{Deserialize, Serialize};

/// sRGB color token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Builds a token from its channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Complete semantic palette for one theme variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// App background.
    pub bg: Rgb,
    /// Main pane and sidebar surface.
    pub panel: Rgb,
    /// Elevated surface (player bar, popovers, inputs).
    pub well: Rgb,
    /// Hairline borders.
    pub line: Rgb,
    /// Primary text.
    pub fg: Rgb,
    /// Secondary text.
    pub soft: Rgb,
    /// Tertiary text and placeholders.
    pub faint: Rgb,
    /// Accent for focus, selection, and primary actions.
    pub accent: Rgb,
    /// Text drawn on top of `accent`.
    pub on_accent: Rgb,
    /// Success tone.
    pub ok: Rgb,
    /// Warning and error tone.
    pub warn: Rgb,
}

/// Shape token: `claveso-server` uses square corners (`--shape-radius: 0`).
pub const SHAPE_RADIUS: u8 = 0;

/// Theme variant selectable by the user.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeVariant {
    /// `terminal-dark`.
    #[default]
    Dark,
    /// `terminal-light`.
    Light,
}

impl ThemeVariant {
    /// Returns the other variant.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Returns the `claveso-server` theme name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "terminal-dark",
            Self::Light => "terminal-light",
        }
    }

    /// Returns the palette for this variant.
    #[must_use]
    pub const fn palette(self) -> Palette {
        match self {
            Self::Dark => TERMINAL_DARK,
            Self::Light => TERMINAL_LIGHT,
        }
    }
}

/// `terminal-dark` palette.
pub const TERMINAL_DARK: Palette = Palette {
    bg: Rgb::new(0x0e, 0x0e, 0x0e),
    panel: Rgb::new(0x13, 0x13, 0x13),
    well: Rgb::new(0x1b, 0x1b, 0x1b),
    line: Rgb::new(0x2a, 0x2a, 0x2a),
    fg: Rgb::new(0xed, 0xed, 0xed),
    soft: Rgb::new(0xa8, 0xa8, 0xa8),
    faint: Rgb::new(0x8c, 0x8c, 0x8c),
    accent: Rgb::new(0x8e, 0xa5, 0xff),
    on_accent: Rgb::new(0x0e, 0x0e, 0x0e),
    ok: Rgb::new(0x4c, 0xc3, 0x8a),
    warn: Rgb::new(0xff, 0x7a, 0x52),
};

/// `terminal-light` palette.
pub const TERMINAL_LIGHT: Palette = Palette {
    bg: Rgb::new(0xfa, 0xfa, 0xfa),
    panel: Rgb::new(0xff, 0xff, 0xff),
    well: Rgb::new(0xf0, 0xf0, 0xf0),
    line: Rgb::new(0xe2, 0xe2, 0xe2),
    fg: Rgb::new(0x11, 0x11, 0x11),
    soft: Rgb::new(0x54, 0x54, 0x54),
    faint: Rgb::new(0x70, 0x70, 0x70),
    accent: Rgb::new(0x31, 0x55, 0xf0),
    on_accent: Rgb::new(0xff, 0xff, 0xff),
    ok: Rgb::new(0x15, 0x80, 0x3d),
    warn: Rgb::new(0xc2, 0x41, 0x0c),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_match_the_server_theme_tokens() {
        assert_eq!(
            ThemeVariant::Light.palette().soft,
            Rgb::new(0x54, 0x54, 0x54)
        );
        assert_eq!(
            ThemeVariant::Light.palette().faint,
            Rgb::new(0x70, 0x70, 0x70)
        );
        assert_eq!(ThemeVariant::Dark.toggled(), ThemeVariant::Light);
    }
}
