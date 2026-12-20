use claveso_core::protocol::{Album, Artist, ArtistDetail, AutoplaySeed, FavoriteKind, Id, Track};
use rune::{El, col, row, text};

use crate::state::{AppState, ArtistTab, Detail, RelatedSection, Route};
use crate::theme::{MONO_SM, RADIUS, TYPE_BODY, TYPE_CAPTION, TYPE_HERO, size, space};
use crate::widgets::{
    CoverSize, MediaRow, TrackRow, artist_avatar, artist_image, cover, favorite_button, media_row,
    placeholder_text, secondary_button, tab, tab_strip, track_row,
};
use claveso_core::format as fmt;
use claveso_core::{Command, protocol::EnabledConnector};

pub(crate) fn view(state: &AppState, id: Id) -> El {
    let p = state.palette();
    let l = state.locale();
    let Detail::Artist(detail) = &state.library.detail else {
        return placeholder_text(
            l.t("common.loading")
                .arg("what", l.t("common.artist").to_string().to_lowercase()),
            p,
        );
    };
    if detail.artist.id != id {
        return placeholder_text(
            l.t("common.loading")
                .arg("what", l.t("common.artist").to_string().to_lowercase()),
            p,
        );
    }

    let current = state.artist_tab;
    let tabs = tab_strip(
        "artist-tabs",
        [
            ("Overview", l.t("common.overview"), ArtistTab::Overview),
            ("Albums", l.t("common.albums"), ArtistTab::Albums),
            ("About", l.t("common.about"), ArtistTab::About),
        ]
        .map(|(id, label, t)| {
            tab(
                format!("artist-tab-{id}"),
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
                text(fmt::bio_preview(l, detail.bio.as_deref()))
                    .font(TYPE_BODY)
                    .color(p.soft)
                    .wrap(),
            )
            .child(top_tracks(state, &state.library.top_tracks))
            .child(similar_artists(state, &state.library.similar_artists))
            .child(albums(state, &detail.albums)),
        ArtistTab::Albums => albums(state, &detail.albums),
        ArtistTab::About => {
            let mut about = col().gap(space::MD).child(
                text(fmt::bio(l, detail.bio.as_deref()))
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
    let l = state.locale();
    let artist_id = detail.artist.id;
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
            row()
                .gap(space::LG)
                .center_y()
                .child(artist_image(state, &detail.artist, &detail.artist.name))
                .child(
                    col()
                        .justify_end()
                        .gap(space::SM)
                        .child(text(detail.artist.name.clone()).font(TYPE_HERO).color(p.fg))
                        .child(
                            text(
                                l.t("common.in_your_library")
                                    .arg("count", l.count("format.albums", detail.albums.len()))
                                    .to_string(),
                            )
                            .font(MONO_SM)
                            .color(p.soft),
                        ),
                ),
        )
        .child(
            row()
                .gap(space::SM)
                .center_y()
                .child(secondary_button(
                    "artist-autoplay-btn",
                    l.t("common.autoplay"),
                    None,
                    p,
                    move |s: &mut AppState| {
                        s.dispatch(Command::Autoplay {
                            seed: AutoplaySeed::Artist { id: artist_id },
                            limit: None,
                        });
                    },
                ))
                .child(favorite_button(
                    "artist-favorite",
                    FavoriteKind::Artist,
                    detail.artist.id,
                    detail.artist.favorite,
                    state,
                )),
        )
}

fn albums(state: &AppState, albums: &[Album]) -> El {
    let p = state.palette();
    let l = state.locale();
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
                            l.count("format.tracks", album.track_count)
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

fn related_status_key<T>(section: &RelatedSection<T>) -> Option<&'static str> {
    if section.items.is_empty() {
        if !section.loaded {
            Some("common.related_loading")
        } else if section.pending {
            Some("common.related_pending")
        } else {
            Some("common.related_empty")
        }
    } else {
        None
    }
}

fn source_line(
    state: &AppState,
    sources: &[String],
    connectors: &[EnabledConnector],
) -> Option<El> {
    let p = state.palette();
    fmt::related_sources(state.locale(), sources, connectors)
        .map(|attribution| text(attribution).font(TYPE_CAPTION).color(p.faint))
}

fn top_tracks(state: &AppState, section: &RelatedSection<Track>) -> El {
    let p = state.palette();
    let l = state.locale();
    let mut out = col().key("artist-top-tracks").gap(space::MD).child(
        text(l.t("common.related_top_tracks").to_string())
            .font(TYPE_CAPTION)
            .color(p.soft),
    );
    if let Some(key) = related_status_key(section) {
        out = out.child(placeholder_text(l.t(key), p).key("artist-top-tracks-status"));
    } else {
        for (idx, track) in section.items.iter().enumerate() {
            let id = track.id;
            out = out.child(track_row(
                state,
                TrackRow {
                    key: format!("artist-top-track-{id}"),
                    track,
                    number: Some(idx),
                    show_cover: true,
                    show_spec: false,
                    entry: None,
                },
                move |s: &mut AppState| {
                    s.dispatch(Command::PlayQueue {
                        tracks: vec![id],
                        start_index: 0,
                    });
                },
            ));
        }
        if section.pending {
            out = out.child(
                text(l.t("common.related_pending").to_string())
                    .font(TYPE_CAPTION)
                    .color(p.faint)
                    .key("artist-top-tracks-pending"),
            );
        }
    }
    if let Some(line) = source_line(state, &section.sources, state.server_connectors()) {
        out = out.child(line);
    }
    out
}

fn similar_artists(state: &AppState, section: &RelatedSection<Artist>) -> El {
    let p = state.palette();
    let l = state.locale();
    let mut out = col().key("artist-similar-artists").gap(space::MD).child(
        text(l.t("common.related_similar_artists").to_string())
            .font(TYPE_CAPTION)
            .color(p.soft),
    );
    if let Some(key) = related_status_key(section) {
        out = out.child(placeholder_text(l.t(key), p).key("artist-similar-artists-status"));
    } else {
        for artist in &section.items {
            let id = artist.id;
            out = out.child(
                media_row(
                    MediaRow {
                        key: format!("artist-similar-{id}"),
                        title: artist.name.clone(),
                        subtitle: None,
                        trailing: None,
                        thumb: Some(artist_avatar(state, id, &artist.name, size::AVATAR_SM)),
                    },
                    p,
                )
                .role("button")
                .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(id))),
            );
        }
        if section.pending {
            out = out.child(
                text(l.t("common.related_pending").to_string())
                    .font(TYPE_CAPTION)
                    .color(p.faint)
                    .key("artist-similar-artists-pending"),
            );
        }
    }
    if let Some(line) = source_line(state, &section.sources, state.server_connectors()) {
        out = out.child(line);
    }
    out
}
