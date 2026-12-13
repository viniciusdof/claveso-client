use claveso_core::protocol::{Album, ArtistDetail, FavoriteKind, Id};
use rune::{El, col, row, text};

use crate::state::{AppState, ArtistTab, Detail, Route};
use crate::theme::{MONO_SM, RADIUS, TYPE_BODY, TYPE_HERO, size, space};
use crate::widgets::{
    CoverSize, MediaRow, cover, favorite_button, media_row, placeholder_text, tab, tab_strip,
};
use claveso_core::format as fmt;

pub(crate) fn view(state: &AppState, id: Id) -> El {
    let p = state.palette();
    let Detail::Artist(detail) = &state.library.detail else {
        return placeholder_text("Loading artist...", p);
    };
    if detail.artist.id != id {
        return placeholder_text("Loading artist...", p);
    }

    let current = state.artist_tab;
    let tabs = tab_strip(
        "artist-tabs",
        [
            ("Overview", ArtistTab::Overview),
            ("Albums", ArtistTab::Albums),
            ("About", ArtistTab::About),
        ]
        .map(|(label, t)| {
            tab(
                format!("artist-tab-{label}"),
                label,
                t == current,
                p,
                move |s: &mut AppState| s.artist_tab = t,
            )
        }),
        p,
    );

    let body = match current {
        ArtistTab::Overview => col()
            .gap(space::XL)
            .child(
                text(fmt::bio_preview(detail.bio.as_deref()))
                    .font(TYPE_BODY)
                    .color(p.soft)
                    .wrap(),
            )
            .child(albums(state, &detail.albums)),
        ArtistTab::Albums => albums(state, &detail.albums),
        ArtistTab::About => {
            let mut about = col().gap(space::MD).child(
                text(fmt::bio(detail.bio.as_deref()))
                    .font(TYPE_BODY)
                    .color(p.soft)
                    .wrap(),
            );
            if let Some(url) = &detail.url {
                about = about.child(text(url.clone()).font(MONO_SM).color(p.accent));
            }
            about
        }
    };

    col()
        .key("artist-detail-view")
        .w_full()
        .gap(space::XL)
        .child(banner(state, detail))
        .child(tabs)
        .child(body)
}

fn banner(state: &AppState, detail: &ArtistDetail) -> El {
    let p = state.palette();
    row()
        .key("artist-hero-banner")
        .w_full()
        .h(size::ARTIST_BANNER)
        .radius(RADIUS)
        .fill(p.panel)
        .border(size::HAIRLINE, p.line)
        .padding(space::X3)
        .justify_between()
        .child(
            col()
                .justify_end()
                .gap(space::SM)
                .child(text(detail.artist.name.clone()).font(TYPE_HERO).color(p.fg))
                .child(
                    text(format!(
                        "{} in your library",
                        fmt::plural(detail.albums.len(), "album")
                    ))
                    .font(MONO_SM)
                    .color(p.soft),
                ),
        )
        .child(favorite_button(
            "artist-favorite",
            FavoriteKind::Artist,
            detail.artist.id,
            detail.artist.favorite,
            p,
        ))
}

fn albums(state: &AppState, albums: &[Album]) -> El {
    let p = state.palette();
    albums.iter().fold(
        col().key("artist-albums-list").gap(space::MD),
        |acc, album| {
            let album_id = album.id;
            acc.child(
                media_row(
                    MediaRow {
                        key: format!("artist-album-{album_id}"),
                        title: album.title.clone(),
                        subtitle: None,
                        trailing: Some(format!(
                            "{} · {}",
                            album.release_date.as_deref().unwrap_or("—"),
                            fmt::plural(album.track_count, "track")
                        )),
                        thumb: Some(cover(state, Some(album_id), CoverSize::Thumb, &album.title)),
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.navigate(Route::AlbumDetail(album_id))),
            )
        },
    )
}
