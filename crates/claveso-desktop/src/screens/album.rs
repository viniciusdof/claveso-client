use claveso_core::Command;
use claveso_core::protocol::{AlbumDetail, ArtistRef, FavoriteKind, Id, Track};
use rune::{El, ScrollSpec, col, row, spacer, text, text_input};

use crate::icons;
use crate::state::{AppState, Detail, Route};
use crate::theme::{RADIUS, TYPE_BODY, TYPE_CAPTION, TYPE_HERO, size, space};
use crate::widgets::{
    CoverSize, TrackRow, cover, favorite_button, genre_tags, icon_button, link_text, person_row,
    placeholder_text, primary_button, secondary_button, track_row,
};
use claveso_core::format as fmt;

pub(crate) fn view(state: &AppState, id: Id, compact: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    let Detail::Album(detail) = &state.library.detail else {
        return placeholder_text(
            l.t("common.loading")
                .arg("what", l.t("common.album").to_string().to_lowercase()),
            p,
        );
    };
    if detail.album.id != id {
        return placeholder_text(
            l.t("common.loading")
                .arg("what", l.t("common.album").to_string().to_lowercase()),
            p,
        );
    }
    let heading = col()
        .key("album-heading")
        .min_w(0.0)
        .gap(space::LG)
        .child(
            text(detail.album.title.clone())
                .font(TYPE_HERO)
                .color(p.fg)
                .wrap(),
        )
        .child(meta_line(state, detail))
        .child(genre_tags("album-genres", album_genres(detail), p));

    if compact {
        let header = row()
            .key("album-detail-2col")
            .w_full()
            .gap(space::XL)
            .child(heading.grow(1.0))
            .child(
                col()
                    .key("album-right-art")
                    .w(size::HERO_COVER_SM)
                    .child(cover(
                        state,
                        Some(detail.album.id),
                        CoverSize::HeroCompact,
                        &detail.album.title,
                    )),
            );
        return col()
            .key("album-detail-view")
            .w_full()
            .h_full()
            .min_h(0.0)
            .gap(space::LG)
            .child(header)
            .child(actions(state, detail))
            .child(tracks(
                state,
                detail,
                Some(contributors_strip(state, detail)),
            ));
    }

    let left = col()
        .key("album-left")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .gap(space::LG)
        .child(heading)
        .child(actions(state, detail))
        .child(tracks(state, detail, None));

    row()
        .key("album-detail-2col")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(space::X4)
        .child(left)
        .child(side_column(state, detail))
}

fn album_genres(detail: &AlbumDetail) -> &[String] {
    detail.tracks.first().map_or(&[], |t| &t.genres)
}

fn contributors(detail: &AlbumDetail) -> Vec<&ArtistRef> {
    let mut out: Vec<&ArtistRef> = Vec::new();
    for artist in detail
        .album
        .artists
        .iter()
        .chain(detail.tracks.iter().flat_map(|t| &t.artists))
    {
        if !out.iter().any(|a| a.id == artist.id) {
            out.push(artist);
        }
    }
    out
}

fn meta_line(state: &AppState, detail: &AlbumDetail) -> El {
    let p = state.palette();
    let l = state.locale();
    let album = &detail.album;
    let artists = album
        .artists
        .iter()
        .fold(row().gap(space::SM).center_y(), |acc, artist| {
            let artist_id = artist.id;
            acc.child(link_text(
                format!("album-meta-artist-{artist_id}"),
                artist.name.clone(),
                TYPE_BODY,
                p.fg,
                move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id)),
            ))
        });
    let facts = [
        album
            .release_date
            .clone()
            .unwrap_or_else(|| l.t("common.unknown_date").to_string()),
        l.count("format.tracks", detail.tracks.len()).to_string(),
        fmt::duration_ms(album.duration_ms.max(0).cast_unsigned()),
    ]
    .join(" · ");
    row()
        .key("album-meta")
        .gap(space::SM)
        .center_y()
        .child(artists)
        .child(text(format!("· {facts}")).font(TYPE_CAPTION).color(p.soft))
}

fn actions(state: &AppState, detail: &AlbumDetail) -> El {
    let p = state.palette();
    let l = state.locale();
    let album_id = detail.album.id;
    let track_ids: Vec<Id> = detail.tracks.iter().map(|t| t.id).collect();
    let queue_ids = track_ids.clone();
    row()
        .key("album-actions")
        .w_full()
        .gap(space::MD)
        .center_y()
        .child(primary_button(
            "album-play-btn",
            l.t("common.play"),
            Some(&icons::PLAY),
            p,
            move |s: &mut AppState| {
                s.dispatch(Command::PlayAlbum {
                    album_id,
                    start_index: 0,
                });
            },
        ))
        .child(secondary_button(
            "album-shuffle-btn",
            l.t("common.shuffle"),
            Some(&icons::SHUFFLE),
            p,
            move |s: &mut AppState| {
                s.dispatch(Command::PlayAlbum {
                    album_id,
                    start_index: 0,
                });
                s.dispatch(Command::SetShuffle { enabled: true });
            },
        ))
        .child(icon_button(
            "album-add-btn",
            l.t("common.add_album_to_playlist"),
            &icons::PLUS,
            p,
            move |s: &mut AppState| s.start_add_to_playlist(track_ids.clone()),
        ))
        .child(icon_button(
            "album-queue-btn",
            l.t("common.add_album_to_queue"),
            &icons::LIST_PLUS,
            p,
            move |s: &mut AppState| {
                s.dispatch(Command::Enqueue {
                    tracks: queue_ids.clone(),
                });
            },
        ))
        .child(favorite_button(
            "album-favorite",
            FavoriteKind::Album,
            album_id,
            detail.album.favorite,
            state,
        ))
        .child(spacer())
        .child(
            text_input(&state.page_filter, TYPE_BODY)
                .single_line()
                .key("album-search")
                .label(l.t("common.search_in_album"))
                .placeholder(l.t("common.search_in_album"), p.faint)
                .color(p.fg)
                .w(size::FILTER_W)
                .py(space::MD)
                .px(space::LG)
                .radius(RADIUS)
                .fill(p.well)
                .border(size::HAIRLINE, p.line)
                .on_edit(|s: &mut AppState| &mut s.page_filter),
        )
}

fn matches_filter(track: &Track, needle: &str) -> bool {
    needle.is_empty()
        || track.title.to_lowercase().contains(needle)
        || track
            .artists
            .iter()
            .any(|a| a.name.to_lowercase().contains(needle))
}

fn tracks(state: &AppState, detail: &AlbumDetail, footer: Option<El>) -> El {
    let album_id = detail.album.id;
    let needle = state.page_filter.text.trim().to_lowercase();
    let list = col()
        .key("album-tracks")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .gap(space::XS);
    let mut shown = 0usize;
    let mut list = detail
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| matches_filter(track, &needle))
        .fold(list, |acc, (idx, track)| {
            shown += 1;
            acc.child(track_row(
                state,
                TrackRow {
                    key: format!("album-track-{}", track.id),
                    track,
                    number: Some(idx),
                    show_cover: false,
                    show_spec: true,
                    entry: None,
                },
                move |s: &mut AppState| {
                    s.dispatch(Command::PlayAlbum {
                        album_id,
                        start_index: idx,
                    });
                },
            ))
        });
    if shown == 0 {
        list = list.child(placeholder_text(
            state.locale().t("common.no_matching_tracks"),
            state.palette(),
        ));
    }
    if let Some(footer) = footer {
        list = list.child(footer);
    }
    list
}

fn contributors_strip(state: &AppState, detail: &AlbumDetail) -> El {
    contributors(detail).into_iter().fold(
        row()
            .key("album-artists")
            .w_full()
            .flex_wrap()
            .gap(space::MD),
        |acc, artist| {
            let artist_id = artist.id;
            acc.child(
                person_row(
                    state,
                    format!("album-artist-{artist_id}"),
                    artist_id,
                    &artist.name,
                )
                .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id))),
            )
        },
    )
}

fn side_column(state: &AppState, detail: &AlbumDetail) -> El {
    let artists = contributors(detail).into_iter().fold(
        col()
            .key("album-artists")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .gap(space::MD),
        |acc, artist| {
            let artist_id = artist.id;
            acc.child(
                person_row(
                    state,
                    format!("album-artist-{artist_id}"),
                    artist_id,
                    &artist.name,
                )
                .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id))),
            )
        },
    );
    col()
        .key("album-right-art")
        .w(size::HERO_COVER)
        .h_full()
        .min_h(0.0)
        .gap(space::XL)
        .child(cover(
            state,
            Some(detail.album.id),
            CoverSize::Hero,
            &detail.album.title,
        ))
        .child(artists)
}
