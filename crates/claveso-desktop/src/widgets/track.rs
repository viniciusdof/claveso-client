use claveso_core::Command;
use claveso_core::protocol::{FavoriteKind, Id, Track};
use rune::{El, Icon, col, el, icon, row, text};

use super::media::{CoverSize, cover};
use super::text::truncated_text;
use crate::icons;
use crate::state::{AppState, Route};
use crate::theme::{
    MONO_MD, MONO_SM, Palette, RADIUS, TYPE_BODY, TYPE_BODY_BOLD, TYPE_CAPTION, size, space,
};
use claveso_core::format as fmt;
use claveso_core::i18n::Text;

pub(crate) struct TrackRow<'a> {
    pub(crate) key: String,
    pub(crate) track: &'a Track,
    pub(crate) number: Option<usize>,
    pub(crate) show_cover: bool,
    pub(crate) show_spec: bool,
    pub(crate) entry: Option<PlaylistSlot>,
}

/// Position of a row inside an editable playlist.
#[derive(Clone, Copy)]
pub(crate) struct PlaylistSlot {
    pub(crate) playlist_id: Id,
    pub(crate) position: usize,
    pub(crate) len: usize,
}

pub(crate) fn track_row(
    state: &AppState,
    item: TrackRow<'_>,
    on_play: impl Fn(&mut AppState) + 'static,
) -> El {
    let p = state.palette();
    let TrackRow {
        key,
        track,
        number,
        show_cover,
        show_spec,
        entry,
    } = item;
    let track_id = track.id;
    let is_playing = state
        .snapshot
        .now_playing
        .track
        .as_ref()
        .is_some_and(|t| t.id == track_id);

    let mut out = row()
        .key(key.clone())
        .role("button")
        .label(track.title.clone())
        .w_full()
        .h(size::ROW)
        .px(space::LG)
        .gap(space::LG)
        .radius(RADIUS)
        .center_y()
        .fill(if is_playing { p.well } else { p.panel })
        .on_press(on_play);

    if let Some(number) = number {
        out = out.child(
            el().w(space::X3).child(
                text(if is_playing {
                    "▸".to_owned()
                } else {
                    (number + 1).to_string()
                })
                .font(MONO_MD)
                .color(if is_playing { p.accent } else { p.faint }),
            ),
        );
    }
    if show_cover {
        out = out.child(cover(
            state,
            track.album.as_ref().map(|a| a.id),
            CoverSize::Thumb,
            &track.title,
        ));
    }
    out = out.child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .child(truncated_text(
                track.title.clone(),
                if is_playing {
                    TYPE_BODY_BOLD
                } else {
                    TYPE_BODY
                },
                p.fg,
            ))
            .child(truncated_text(
                {
                    let mut caption = fmt::artists(state.locale(), &track.artists);
                    if show_spec && let Some(position) = fmt::track_position(state.locale(), track)
                    {
                        caption.push_str(" · ");
                        caption.push_str(&position);
                    }
                    caption
                },
                TYPE_CAPTION,
                p.soft,
            )),
    );
    if show_spec {
        out = out.child(text(fmt::audio_spec(track)).font(MONO_SM).color(p.faint));
    }
    out.child(track_actions(&key, track, entry, state)).child(
        text(fmt::duration_ms(fmt::track_duration_ms(track)))
            .font(MONO_MD)
            .color(p.soft),
    )
}

fn track_actions(key: &str, track: &Track, entry: Option<PlaylistSlot>, state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let track_id = track.id;
    let favorite = track.favorite;
    let action = |suffix: &str, label: Text, glyph: &'static Icon| {
        action_button(format!("{key}-{suffix}"), label, glyph, p)
    };
    let actions = row()
        .gap(space::SM)
        .center_y()
        .child(
            action(
                "favorite",
                if favorite {
                    l.t("common.unfavorite")
                } else {
                    l.t("common.favorite")
                },
                if favorite {
                    &icons::STAR_FILLED
                } else {
                    &icons::STAR
                },
            )
            .on_press(move |s: &mut AppState| {
                s.dispatch(Command::SetFavorite {
                    kind: FavoriteKind::Track,
                    id: track_id,
                    favorite: !favorite,
                });
            }),
        )
        .child(
            action("add", l.t("common.add_to_playlist_action"), &icons::PLUS).on_press(
                move |s: &mut AppState| {
                    s.start_add_to_playlist(vec![track_id]);
                },
            ),
        )
        .child(
            action("queue", l.t("common.add_to_queue"), &icons::LIST_PLUS).on_press(
                move |s: &mut AppState| {
                    s.dispatch(Command::Enqueue {
                        tracks: vec![track_id],
                    });
                },
            ),
        )
        .child(
            action("info", l.t("common.lyrics_credits"), &icons::INFO)
                .on_press(move |s: &mut AppState| s.navigate(Route::SongDetail(track_id))),
        );
    let Some(PlaylistSlot {
        playlist_id: id,
        position,
        len,
    }) = entry
    else {
        return actions;
    };
    let mut actions = actions;
    if position > 0 {
        actions = actions.child(
            action("up", l.t("common.move_up"), &icons::ARROW_UP).on_press(
                move |s: &mut AppState| {
                    s.dispatch(Command::MoveInPlaylist {
                        id,
                        from: position,
                        to: position - 1,
                    });
                },
            ),
        );
    }
    if position + 1 < len {
        actions = actions.child(
            action("down", l.t("common.move_down"), &icons::ARROW_DOWN).on_press(
                move |s: &mut AppState| {
                    s.dispatch(Command::MoveInPlaylist {
                        id,
                        from: position,
                        to: position + 1,
                    });
                },
            ),
        );
    }
    actions.child(
        action("remove", l.t("common.remove_from_playlist"), &icons::TRASH).on_press(
            move |s: &mut AppState| {
                s.dispatch(Command::RemoveFromPlaylist { id, position });
            },
        ),
    )
}

fn action_button(key: String, label: Text, glyph: &'static Icon, p: Palette) -> El {
    let label = String::from(label);
    el().key(key)
        .role("button")
        .label(label.clone())
        .help(label)
        .size(size::ICON_BUTTON_SM, size::ICON_BUTTON_SM)
        .radius(RADIUS)
        .center()
        .fill(p.well)
        .child(icon(glyph, size::ICON_SM).color(p.soft))
}
