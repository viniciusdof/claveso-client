use claveso_core::Command;
use rune::{El, col, row, text};

use crate::state::AppState;
use crate::theme::{MONO_SM, space};
use crate::widgets::{
    MediaRow, TrackRow, album_card, artist_card, media_row, placeholder_text, section_title,
    track_row,
};

const CARD_LIMIT: usize = 5;
const ARTIST_LIMIT: usize = 6;

pub(crate) fn view(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let out = col().key("search-view").w_full().gap(space::XL);
    let Some(res) = &state.library.search_results else {
        return out.child(placeholder_text(l.t("common.search_prompt"), p));
    };
    let mut out = out.child(
        text(format!(
            "{} · {} · {}",
            l.count("format.tracks", res.tracks.len()),
            l.count("format.albums", res.albums.len()),
            l.count("format.artists", res.artists.len())
        ))
        .font(MONO_SM)
        .color(p.faint),
    );
    if !res.tracks.is_empty() {
        let list = res.tracks.iter().fold(
            col().key("search-tracks").w_full().gap(space::SM),
            |acc, track| {
                let track_id = track.id;
                acc.child(track_row(
                    state,
                    TrackRow {
                        key: format!("search-track-{track_id}"),
                        track,
                        number: None,
                        show_cover: true,
                        show_spec: false,
                        entry: None,
                    },
                    move |s: &mut AppState| {
                        s.dispatch(Command::PlayQueue {
                            tracks: vec![track_id],
                            start_index: 0,
                        });
                    },
                ))
            },
        );
        out = out
            .child(section_title(l.t("common.tracks"), p))
            .child(list);
    }
    if !res.albums.is_empty() {
        let cards = res.albums.iter().take(CARD_LIMIT).fold(
            row()
                .key("search-albums")
                .w_full()
                .flex_wrap()
                .gap(space::LG),
            |acc, album| acc.child(album_card(state, "search-album", album)),
        );
        out = out
            .child(section_title(l.t("common.albums"), p))
            .child(cards);
    }
    if !res.artists.is_empty() {
        let cards = res.artists.iter().take(ARTIST_LIMIT).fold(
            row()
                .key("search-artists")
                .w_full()
                .flex_wrap()
                .gap(space::XL),
            |acc, artist| acc.child(artist_card(state, "search-artist", artist)),
        );
        out = out
            .child(section_title(l.t("common.artists"), p))
            .child(cards);
    }
    if state.library.search_next.is_some() {
        out = out.child(
            media_row(
                MediaRow {
                    key: "search-load-more".to_owned(),
                    title: l.t("common.load_more").to_string(),
                    subtitle: None,
                    trailing: None,
                    thumb: None,
                },
                p,
            )
            .role("button")
            .on_press(|s: &mut AppState| s.load_more_search()),
        );
    }
    out
}
