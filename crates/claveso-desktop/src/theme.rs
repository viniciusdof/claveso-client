use claveso_core::theme::Rgb;
pub(crate) use claveso_core::theme::ThemeVariant;
use rune::color::{Color, srgb_decode};
use rune::tok::TextStyle;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Theme {
    pub(crate) variant: ThemeVariant,
    pub(crate) palette: Palette,
}

impl Theme {
    pub(crate) fn new(variant: ThemeVariant) -> Self {
        Self {
            variant,
            palette: Palette::new(variant),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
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
    pub(crate) ok: Color,
    pub(crate) warn: Color,
}

fn color(rgb: Rgb) -> Color {
    let channel = |v: u8| srgb_decode(f32::from(v) / 255.0);
    Color {
        r: channel(rgb.r),
        g: channel(rgb.g),
        b: channel(rgb.b),
        a: 1.0,
    }
}

impl Palette {
    fn new(variant: ThemeVariant) -> Self {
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
            on_accent: color(t.on_accent),
            ok: color(t.ok),
            warn: color(t.warn),
        }
    }
}

pub(crate) mod space {
    pub(crate) const XXS: f32 = 2.0;
    pub(crate) const XS: f32 = 4.0;
    pub(crate) const SM: f32 = 6.0;
    pub(crate) const MD: f32 = 8.0;
    pub(crate) const LG: f32 = 12.0;
    pub(crate) const XL: f32 = 16.0;
    pub(crate) const XXL: f32 = 20.0;
    pub(crate) const X3: f32 = 24.0;
    pub(crate) const X4: f32 = 32.0;
}

/// `claveso-server` ships square corners (`--shape-radius: 0`), so the client keeps none.
pub(crate) const RADIUS: f32 = claveso_core::theme::SHAPE_RADIUS as f32;

pub(crate) mod size {
    pub(crate) const HAIRLINE: f32 = 1.0;
    pub(crate) const STROKE: f32 = 2.0;
    pub(crate) const ICON_XS: f32 = 12.0;
    pub(crate) const ICON_SM: f32 = 14.0;
    pub(crate) const ICON_MD: f32 = 16.0;
    pub(crate) const ICON_LG: f32 = 18.0;
    pub(crate) const ICON_BUTTON_SM: f32 = 28.0;
    pub(crate) const ICON_BUTTON: f32 = 32.0;
    pub(crate) const CONTROL: f32 = 36.0;
    pub(crate) const PLAY_BUTTON: f32 = 40.0;
    pub(crate) const NAV_ROW: f32 = 34.0;
    pub(crate) const NAV_SUB_ROW: f32 = 28.0;
    pub(crate) const ROW: f32 = 48.0;
    pub(crate) const THUMB: f32 = 40.0;
    pub(crate) const AVATAR_SM: f32 = 40.0;
    pub(crate) const AVATAR_LG: f32 = 96.0;
    pub(crate) const CARD_COVER: f32 = 132.0;
    pub(crate) const HERO_COVER_SM: f32 = 148.0;
    pub(crate) const HERO_COVER: f32 = 256.0;
    pub(crate) const ARTIST_BANNER: f32 = 180.0;
    pub(crate) const ARTIST_IMAGE: f32 = 112.0;
    pub(crate) const SIDEBAR_W: f32 = 216.0;
    pub(crate) const COMPACT_W: f32 = 1220.0;
    pub(crate) const BAR_H: f32 = 44.0;
    pub(crate) const PLAYER_BAR_H: f32 = 68.0;
    pub(crate) const SEARCH_W: f32 = 320.0;
    pub(crate) const SEARCH_W_SM: f32 = 200.0;
    pub(crate) const NOW_PLAYING_W: f32 = 280.0;
    pub(crate) const FILTER_W: f32 = 220.0;
    pub(crate) const POPOVER_W: f32 = 360.0;
    pub(crate) const POPOVER_SM_W: f32 = 280.0;
    pub(crate) const POPOVER_VOL_W: f32 = 224.0;
    pub(crate) const POPOVER_LIST_MAX_H: f32 = 320.0;
    pub(crate) const MODAL_W: f32 = 420.0;
    pub(crate) const CONTENT_MAX_W: f32 = 720.0;
    pub(crate) const SLIDER_TRACK: f32 = 4.0;
    pub(crate) const SLIDER_THUMB: f32 = 12.0;
}

pub(crate) const TYPE_HERO: TextStyle = TextStyle::new(36.0, 500.0)
    .mono()
    .variations("'wdth' 87.5")
    .lh(40.0)
    .tracking(-1.4);
pub(crate) const TYPE_SECTION: TextStyle = TextStyle::new(18.0, 600.0).lh(24.0);
pub(crate) const TYPE_BODY: TextStyle = TextStyle::new(15.0, 400.0).lh(22.0);
pub(crate) const TYPE_BODY_BOLD: TextStyle = TextStyle::new(14.0, 600.0).lh(20.0);
pub(crate) const TYPE_CAPTION: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
pub(crate) const TYPE_LYRIC_ACTIVE: TextStyle = TextStyle::new(24.0, 600.0).lh(32.0);
pub(crate) const TYPE_LYRIC: TextStyle = TextStyle::new(19.0, 400.0).lh(26.0);
pub(crate) const MONO_SM: TextStyle = TextStyle::new(12.0, 400.0)
    .mono()
    .variations("'wdth' 87.5")
    .lh(16.0);
pub(crate) const MONO_MD: TextStyle = TextStyle::new(13.0, 500.0)
    .mono()
    .variations("'wdth' 87.5")
    .lh(18.0);
