use claveso_core::Command;
use claveso_core::protocol::Id;
use std::rc::Rc;

use rune::{El, GrowthSpec, ScrollSpec, col, row, text};

use crate::state::AppState;
use crate::theme::{MONO_SM, size, space};
use crate::widgets::{TrackRow, chip, page_title, placeholder_text, track_row};

use super::library::filter_note;

pub(crate) fn view(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let title = row()
        .key("tracks-title")
        .w_full()
        .gap(space::MD)
        .center_y()
        .child(page_title(l.t("common.tracks"), p))
        .child(
            text(
                l.count("format.tracks", state.library.tracks_total)
                    .to_string(),
            )
            .font(MONO_SM)
            .color(p.faint),
        );
    let controls = row()
        .key("tracks-controls")
        .w_full()
        .flex_wrap()
        .gap(space::SM)
        .child(chip(
            "tracks-favorites-toggle",
            l.t("common.favorites"),
            state.library.filter.favorites_only,
            p,
            |s: &mut AppState| s.toggle_favorites(),
        ))
        .child(chip(
            "tracks-genre",
            l.t("common.genre"),
            state.library.filter.genre.is_some(),
            p,
            |s: &mut AppState| s.open_genres(),
        ))
        .child(chip(
            "tracks-filters",
            l.t("common.filters"),
            state.library.filter.year.is_some() || state.library.filter.compilation.is_some(),
            p,
            |s: &mut AppState| s.start_filters(),
        ));
    let mut out = col()
        .key("tracks-view")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(space::SM)
        .child(col().gap(space::SM).child(title).child(controls));
    if let Some(note) = filter_note(state, false) {
        out = out.child(note);
    }
    if state.library.tracks.is_empty() {
        return out.child(placeholder_text(l.t("common.no_tracks"), p));
    }
    out.child(list(state))
}

fn list(state: &AppState) -> El {
    let queue = Rc::new(
        state
            .library
            .tracks
            .iter()
            .map(|track| track.id)
            .collect::<Vec<Id>>(),
    );
    col()
        .key("tracks-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .key("tracks-rows")
                .w_full()
                .gap(space::SM)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    state.library.tracks.len(),
                    size::ROW + space::SM,
                    |s: &AppState, index| {
                        format!("tracks-item-{}", s.library.tracks[index].id).into()
                    },
                    move |s: &AppState, index| {
                        let track = &s.library.tracks[index];
                        let queue = Rc::clone(&queue);
                        track_row(
                            s,
                            TrackRow {
                                key: format!("tracks-item-{}", track.id),
                                track,
                                number: Some(index),
                                show_cover: false,
                                show_spec: false,
                                entry: None,
                            },
                            move |s: &mut AppState| {
                                s.dispatch(Command::PlayQueue {
                                    tracks: (*queue).clone(),
                                    start_index: index,
                                });
                            },
                        )
                    },
                )
                .on_visible_rows(|s: &mut AppState, rows| {
                    s.maybe_load_more_tracks(rows.end + 8 >= s.library.tracks.len());
                    false
                }),
        )
}
