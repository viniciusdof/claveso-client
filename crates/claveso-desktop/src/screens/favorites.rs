use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::page_query;
use claveso_core::protocol::{Favorite, FavoriteKind, Id};
use rune::{El, col, row, text};

use crate::state::{AppState, Route};
use crate::theme::{MONO_SM, Palette, space};
use crate::widgets::{
    CoverSize, MediaRow, TrackRow, cover, favorite_button, media_row, page_title, placeholder_text,
    track_row,
};

pub(crate) fn view(state: &AppState) -> El {
    let p = state.palette();
    let title = row()
        .key("favorites-title")
        .w_full()
        .gap(space::MD)
        .center_y()
        .child(page_title("Favorites".to_owned(), p))
        .child(
            text(fmt::plural(state.library.favorites_total, "favorite"))
                .font(MONO_SM)
                .color(p.faint),
        );
    let mut out = col()
        .key("favorites-view")
        .w_full()
        .gap(space::SM)
        .child(title);
    if state.library.favorites.is_empty() {
        return out.child(placeholder_text(
            "No favorites yet. Star a track, album, or artist to see it here.",
            p,
        ));
    }
    out = state
        .library
        .favorites
        .iter()
        .fold(out, |acc, item| acc.child(favorite_row(state, item)));
    if state.library.favorites_total > state.library.favorites_cursor {
        out = out.child(load_more(state));
    }
    out
}

fn favorite_row(state: &AppState, favorite: &Favorite) -> El {
    match favorite {
        Favorite::Track { track } => {
            let track_id = track.id;
            track_row(
                state,
                TrackRow {
                    key: format!("favorites-item-track-{track_id}"),
                    track,
                    number: None,
                    show_cover: false,
                    show_spec: false,
                    entry: None,
                },
                move |s: &mut AppState| {
                    s.dispatch(Command::PlayQueue {
                        tracks: vec![track_id],
                        start_index: 0,
                    });
                },
            )
        }
        Favorite::Album { album } => {
            let p = state.palette();
            let album_id = album.id;
            star_row(
                p,
                FavoriteKind::Album,
                album_id,
                album.title.clone(),
                Some(fmt::artists(&album.artists)),
                Some(cover(state, Some(album_id), CoverSize::Thumb, &album.title)),
                Some(fmt::plural(album.track_count, "track")),
                album.favorite,
                move |s: &mut AppState| s.navigate(Route::AlbumDetail(album_id)),
            )
        }
        Favorite::Artist { artist } => {
            let artist_id = artist.id;
            star_row(
                state.palette(),
                FavoriteKind::Artist,
                artist_id,
                artist.name.clone(),
                None,
                None,
                None,
                artist.favorite,
                move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id)),
            )
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one row builder keeps the three favorite kinds aligned"
)]
fn star_row(
    p: Palette,
    kind: FavoriteKind,
    id: Id,
    title: String,
    subtitle: Option<String>,
    thumb: Option<El>,
    trailing: Option<String>,
    favorite: bool,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let key = format!("favorites-item-{}-{id}", kind.as_str());
    row()
        .w_full()
        .gap(space::SM)
        .center_y()
        .child(
            media_row(
                MediaRow {
                    key: key.clone(),
                    title,
                    subtitle,
                    trailing,
                    thumb,
                },
                p,
            )
            .grow(1.0)
            .role("button")
            .on_press(on_press),
        )
        .child(favorite_button(
            format!("{key}-favorite"),
            kind,
            id,
            favorite,
            p,
        ))
}

fn load_more(state: &AppState) -> El {
    let p = state.palette();
    let offset = state.library.favorites_cursor;
    media_row(
        MediaRow {
            key: "favorites-load-more".to_owned(),
            title: "Load more".to_owned(),
            subtitle: None,
            trailing: Some(format!(
                "{} remaining",
                state.library.favorites_total - offset
            )),
            thumb: None,
        },
        p,
    )
    .role("button")
    .on_press(move |s: &mut AppState| {
        s.dispatch(Command::LoadFavorites {
            query: page_query(Some(offset)),
        });
    })
}
