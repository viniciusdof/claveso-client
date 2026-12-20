use claveso_core::format as fmt;
use claveso_core::protocol::{Album, Artist, Id};
use rune::{El, SurfaceFit, col, el, row, text};

use super::text::truncated_text;
use crate::state::{AppState, COVER_LARGE, COVER_THUMB, ImageOwner, Route};
use crate::theme::{
    MONO_SM, Palette, RADIUS, TYPE_BODY, TYPE_BODY_BOLD, TYPE_CAPTION, size, space,
};

#[derive(Clone, Copy)]
pub(crate) enum CoverSize {
    Thumb,
    Card,
    HeroCompact,
    Hero,
}

impl CoverSize {
    const fn pixels(self) -> u32 {
        match self {
            Self::Thumb | Self::Card => COVER_THUMB,
            Self::HeroCompact | Self::Hero => COVER_LARGE,
        }
    }
}

pub(crate) fn cover(
    state: &AppState,
    album_id: Option<Id>,
    cover_size: CoverSize,
    label: &str,
) -> El {
    let p = state.palette();
    let frame = match cover_size {
        CoverSize::Thumb => el().size(size::THUMB, size::THUMB),
        CoverSize::Card => el().w_full().h(size::CARD_COVER),
        CoverSize::HeroCompact => el().size(size::HERO_COVER_SM, size::HERO_COVER_SM),
        CoverSize::Hero => el().size(size::HERO_COVER, size::HERO_COVER),
    }
    .radius(RADIUS)
    .border(size::HAIRLINE, p.line);

    if let Some(img) = album_id.and_then(|id| {
        state
            .covers
            .image(ImageOwner::Album, id, cover_size.pixels())
    }) {
        return frame.pixels_fit(img.pixels(), SurfaceFit::Fill);
    }
    let font = match cover_size {
        CoverSize::Thumb => MONO_SM,
        CoverSize::Card | CoverSize::HeroCompact | CoverSize::Hero => TYPE_CAPTION,
    };
    frame
        .center()
        .fill(p.well)
        .border_dash(3.0, 3.0)
        .border(size::HAIRLINE, p.faint)
        .child(text(fmt::initials(label)).font(font).color(p.faint))
}

pub(crate) fn artist_image(state: &AppState, artist: &Artist, label: &str) -> El {
    let p = state.palette();
    let frame = el()
        .key("artist-image")
        .size(size::ARTIST_IMAGE, size::ARTIST_IMAGE)
        .radius(RADIUS)
        .border(size::HAIRLINE, p.line);
    if let Some(img) = state
        .covers
        .image(ImageOwner::Artist, artist.id, COVER_THUMB)
    {
        return frame.pixels_fit(img.pixels(), SurfaceFit::Fill);
    }
    frame
        .center()
        .fill(p.well)
        .border_dash(3.0, 3.0)
        .border(size::HAIRLINE, p.faint)
        .child(text(fmt::initials(label)).font(TYPE_CAPTION).color(p.faint))
}

pub(crate) fn artist_avatar(state: &AppState, id: Id, name: &str, side: f32) -> El {
    let p = state.palette();
    if let Some(img) = state.covers.image(ImageOwner::Artist, id, COVER_THUMB) {
        return el()
            .key(format!("artist-avatar-{id}"))
            .size(side, side)
            .radius(RADIUS)
            .border(size::HAIRLINE, p.line)
            .pixels_fit(img.pixels(), SurfaceFit::Fill);
    }
    avatar(name, side, p)
}

fn avatar(name: &str, diameter: f32, p: Palette) -> El {
    let font = if diameter >= size::AVATAR_LG {
        crate::theme::TYPE_SECTION
    } else {
        MONO_SM
    };
    el().size(diameter, diameter)
        .radius(RADIUS)
        .center()
        .fill(p.accent)
        .child(text(fmt::initials(name)).font(font).color(p.on_accent))
}

pub(crate) fn album_card(state: &AppState, key_prefix: &str, album: &Album) -> El {
    let p = state.palette();
    let album_id = album.id;
    col()
        .key(format!("{key_prefix}-{album_id}"))
        .role("button")
        .label(album.title.clone())
        .w(size::CARD_COVER)
        .gap(space::SM)
        .on_press(move |s: &mut AppState| s.navigate(Route::AlbumDetail(album_id)))
        .child(cover(state, Some(album_id), CoverSize::Card, &album.title))
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .justify_between()
                .center_y()
                .child(truncated_text(album.title.clone(), TYPE_BODY_BOLD, p.fg))
                .child(
                    text(album.track_count.to_string())
                        .font(MONO_SM)
                        .color(p.faint),
                ),
        )
        .child(truncated_text(
            fmt::artists(state.locale(), &album.artists),
            TYPE_CAPTION,
            p.soft,
        ))
}

pub(crate) fn artist_card(state: &AppState, key_prefix: &str, artist: &Artist) -> El {
    let p = state.palette();
    let artist_id = artist.id;
    col()
        .key(format!("{key_prefix}-{artist_id}"))
        .role("button")
        .label(artist.name.clone())
        .w(size::AVATAR_LG)
        .center()
        .gap(space::MD)
        .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id)))
        .child(artist_avatar(
            state,
            artist_id,
            &artist.name,
            size::AVATAR_LG,
        ))
        .child(truncated_text(artist.name.clone(), TYPE_CAPTION, p.fg))
}

pub(crate) struct MediaRow {
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) subtitle: Option<String>,
    pub(crate) trailing: Option<String>,
    pub(crate) thumb: Option<El>,
}

pub(crate) fn media_row(item: MediaRow, p: Palette) -> El {
    let mut text_col =
        col()
            .grow(1.0)
            .min_w(0.0)
            .child(truncated_text(item.title.clone(), TYPE_BODY, p.fg));
    if let Some(subtitle) = item.subtitle {
        text_col = text_col.child(truncated_text(subtitle, TYPE_CAPTION, p.soft));
    }
    let mut lead = row().grow(1.0).min_w(0.0).gap(space::LG).center_y();
    if let Some(thumb) = item.thumb {
        lead = lead.child(thumb);
    }
    let mut out = row()
        .key(item.key)
        .label(item.title)
        .w_full()
        .h(size::ROW)
        .px(space::LG)
        .gap(space::LG)
        .border_sides([0.0, 0.0, size::HAIRLINE, 0.0], p.line)
        .center_y()
        .justify_between()
        .child(lead.child(text_col));
    if let Some(trailing) = item.trailing {
        out = out.child(text(trailing).font(MONO_SM).color(p.faint));
    }
    out
}

pub(crate) fn genre_tags(key: &'static str, genres: &[String], p: Palette) -> El {
    genres
        .iter()
        .take(4)
        .fold(row().key(key).gap(space::SM), |acc, genre| {
            acc.child(
                el().px(space::MD)
                    .py(space::XS)
                    .radius(RADIUS)
                    .border(size::HAIRLINE, p.line)
                    .child(text(genre.clone()).font(MONO_SM).color(p.soft)),
            )
        })
}

pub(crate) fn person_row(state: &AppState, key: String, id: Id, name: &str) -> El {
    let p = state.palette();
    row()
        .key(key)
        .role("button")
        .label(name.to_owned())
        .gap(space::MD)
        .center_y()
        .child(artist_avatar(state, id, name, size::AVATAR_SM))
        .child(truncated_text(name.to_owned(), TYPE_BODY, p.fg))
}
