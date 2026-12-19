use claveso_core::Command;
use claveso_core::i18n::Text;
use claveso_core::protocol::{Repeat, Track};
use rune::{Color, Drag, El, Icon, col, el, icon, row, text};

use crate::icons;
use crate::state::{AppState, Popover, Route, Scrub};
use crate::theme::{MONO_SM, RADIUS, TYPE_BODY_BOLD, TYPE_CAPTION, size, space};
use crate::widgets::{
    CoverSize, cover, icon_button, link_text, progress_slider, ratio_to_u64, truncated_text,
};
use claveso_core::format as fmt;

pub(super) fn player_bar(state: &AppState, compact: bool) -> El {
    let p = state.palette();
    if compact {
        return col()
            .key("floating-player-bar")
            .w_full()
            .px(space::XL)
            .py(space::MD)
            .gap(space::SM)
            .radius(RADIUS)
            .fill(p.well)
            .border(size::HAIRLINE, p.line)
            .child(
                row()
                    .w_full()
                    .gap(space::LG)
                    .center_y()
                    .child(transport(state))
                    .child(now_playing(state, true))
                    .child(track_actions(state, true)),
            )
            .child(progress(state, false));
    }
    row()
        .key("floating-player-bar")
        .w_full()
        .h(size::PLAYER_BAR_H)
        .px(space::XL)
        .gap(space::X3)
        .radius(RADIUS)
        .fill(p.well)
        .border(size::HAIRLINE, p.line)
        .center_y()
        .child(transport(state))
        .child(progress(state, true))
        .child(now_playing(state, false))
        .child(track_actions(state, false))
}

fn transport(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let session = &state.snapshot.connect.session;
    let tint = |on: bool| if on { p.accent } else { p.faint };
    let small = |key: &'static str, label: Text, glyph: &'static Icon, color: Color| {
        let label = String::from(label);
        el().key(key)
            .role("button")
            .label(label.clone())
            .help(label)
            .size(size::ICON_BUTTON, size::ICON_BUTTON)
            .radius(RADIUS)
            .center()
            .child(icon(glyph, size::ICON_LG).color(color))
    };
    let playing = state.is_playing();
    let play_label = if playing {
        l.t("common.pause")
    } else {
        l.t("common.play")
    };
    let repeat_icon = match session.repeat {
        Repeat::One => &icons::REPEAT_ONCE,
        Repeat::Off | Repeat::All => &icons::REPEAT,
    };

    row()
        .key("player-transport")
        .gap(space::XS)
        .center_y()
        .child(
            el().key("player-play-pause")
                .role("button")
                .label(play_label.clone())
                .help(play_label)
                .size(size::PLAY_BUTTON, size::PLAY_BUTTON)
                .radius(RADIUS)
                .center()
                .fill(p.fg)
                .border(size::HAIRLINE, p.fg)
                .on_press(|s: &mut AppState| s.dispatch(Command::TogglePlayPause))
                .child(
                    icon(
                        if playing { &icons::PAUSE } else { &icons::PLAY },
                        size::ICON_LG,
                    )
                    .color(p.bg),
                ),
        )
        .child(
            small(
                "player-prev",
                l.t("common.previous"),
                &icons::SKIP_BACK,
                p.soft,
            )
            .on_press(|s: &mut AppState| s.dispatch(Command::Previous)),
        )
        .child(
            small(
                "player-next",
                l.t("common.next"),
                &icons::SKIP_FORWARD,
                p.soft,
            )
            .on_press(|s: &mut AppState| s.dispatch(Command::Next)),
        )
        .child(
            small(
                "player-shuffle",
                l.t("common.shuffle"),
                &icons::SHUFFLE,
                tint(session.shuffle.is_some()),
            )
            .on_press(|s: &mut AppState| s.dispatch(Command::ToggleShuffle)),
        )
        .child(
            small(
                "player-repeat",
                l.t("common.repeat"),
                repeat_icon,
                tint(session.repeat != Repeat::Off),
            )
            .on_press(|s: &mut AppState| s.dispatch(Command::CycleRepeat)),
        )
}

fn progress(state: &AppState, show_volume: bool) -> El {
    let p = state.palette();
    let dur_ms = state
        .snapshot
        .now_playing
        .track
        .as_ref()
        .map_or(0, |t| fmt::track_duration_ms(t).max(1));
    let pos_ms = state
        .snapshot
        .current_position_ms()
        .unwrap_or(0)
        .min(dur_ms);
    let ratio = match state.scrub {
        Some((Scrub::Progress, ratio)) => ratio,
        _ => ratio_of(pos_ms, dur_ms),
    };

    let mut out = row()
        .key("player-progress-row")
        .grow(1.0)
        .min_w(0.0)
        .gap(space::MD)
        .center_y()
        .child(text(fmt::duration_ms(pos_ms)).font(MONO_SM).color(p.soft))
        .child(progress_slider(
            "player-progress",
            state.locale().t("desktop.player.position"),
            ratio,
            state
                .snapshot
                .now_playing
                .waveform
                .as_ref()
                .map(|waveform| waveform.peaks.as_slice()),
            p,
            move |s: &mut AppState, d: &mut Drag, _| {
                if let Some(ratio) = s.scrub_drag(Scrub::Progress, d)
                    && dur_ms > 0
                {
                    s.dispatch(Command::Seek {
                        position_ms: ratio_to_u64(ratio, dur_ms),
                    });
                }
            },
        ))
        .child(text(fmt::duration_ms(dur_ms)).font(MONO_SM).color(p.faint));
    if show_volume {
        out = out.child(volume_button(state));
    }
    out
}

fn volume_button(state: &AppState) -> El {
    let volume = state.snapshot.connect.session.volume;
    popover_button(
        state,
        "player-volume-btn",
        format!("{} ({volume}%)", state.locale().t("common.volume")),
        if volume == 0 {
            &icons::VOLUME_MUTE
        } else {
            &icons::VOLUME
        },
        Popover::Volume,
        false,
    )
}

fn ratio_of(pos_ms: u64, dur_ms: u64) -> f32 {
    if dur_ms == 0 {
        return 0.0;
    }
    let num = u32::try_from(pos_ms).unwrap_or(u32::MAX);
    let den = u32::try_from(dur_ms).unwrap_or(u32::MAX);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "ratio is clamped to 0.0..=1.0 for flex grow"
    )]
    let ratio = (f64::from(num) / f64::from(den)).clamp(0.0, 1.0) as f32;
    ratio
}

fn now_playing(state: &AppState, flex: bool) -> El {
    let p = state.palette();
    let base = if flex {
        row().grow(1.0).min_w(0.0).gap(space::MD).center_y()
    } else {
        row()
            .w(size::NOW_PLAYING_W)
            .min_w(0.0)
            .gap(space::LG)
            .center_y()
    };
    let Some(track) = state.snapshot.now_playing.track.as_ref() else {
        return base
            .key("player-now-playing")
            .child(
                el().size(size::THUMB, size::THUMB)
                    .radius(RADIUS)
                    .fill(p.panel)
                    .border(size::HAIRLINE, p.line),
            )
            .child(
                text(state.locale().t("common.nothing_playing").to_string())
                    .font(TYPE_CAPTION)
                    .color(p.faint),
            );
    };
    let track_id = track.id;
    base.child(
        el().key("player-now-playing")
            .role("button")
            .label(track.title.clone())
            .on_press(move |s: &mut AppState| s.navigate(Route::SongDetail(track_id)))
            .child(cover(
                state,
                track.album.as_ref().map(|a| a.id),
                CoverSize::Thumb,
                &track.title,
            )),
    )
    .child(track_lines(track, state))
}

fn track_lines(track: &Track, state: &AppState) -> El {
    let p = state.palette();
    let track_id = track.id;
    let mut artists = row().min_w(0.0).gap(space::XS);
    for (idx, artist) in track.artists.iter().enumerate() {
        let artist_id = artist.id;
        let name = if idx + 1 < track.artists.len() {
            format!("{},", artist.name)
        } else {
            artist.name.clone()
        };
        artists = artists.child(link_text(
            format!("player-artist-{artist_id}"),
            name,
            TYPE_CAPTION,
            p.soft,
            move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id)),
        ));
    }
    let album = match &track.album {
        Some(album) => {
            let album_id = album.id;
            link_text(
                "player-album",
                album.title.clone(),
                TYPE_CAPTION,
                p.faint,
                move |s: &mut AppState| s.navigate(Route::AlbumDetail(album_id)),
            )
        }
        None => truncated_text(
            state.locale().t("common.single").to_string(),
            TYPE_CAPTION,
            p.faint,
        ),
    };
    col()
        .grow(1.0)
        .min_w(0.0)
        .child(link_text(
            "player-title",
            track.title.clone(),
            TYPE_BODY_BOLD,
            p.fg,
            move |s: &mut AppState| s.navigate(Route::SongDetail(track_id)),
        ))
        .child(artists)
        .child(album)
}

fn popover_button(
    state: &AppState,
    key: &'static str,
    label: String,
    glyph: &'static Icon,
    target: Popover,
    highlighted: bool,
) -> El {
    let p = state.palette();
    let open = state.popover == Some(target);
    el().key(key)
        .role("button")
        .label(label.clone())
        .help(label)
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .radius(RADIUS)
        .center()
        .fill(if open { p.well } else { p.panel })
        .on_press(move |s: &mut AppState| s.toggle_popover(target))
        .child(icon(glyph, size::ICON_MD).color(if open || highlighted {
            p.accent
        } else {
            p.soft
        }))
}

fn track_actions(state: &AppState, show_volume: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    let session = &state.snapshot.connect.session;
    let mut out = row().key("player-actions").gap(space::XS).center_y();
    if let Some(id) = state.snapshot.now_playing.track.as_ref().map(|t| t.id) {
        out = out
            .child(icon_button(
                "player-add-btn",
                l.t("common.add_to_playlist_action"),
                &icons::PLUS,
                p,
                move |s: &mut AppState| s.start_add_to_playlist(vec![id]),
            ))
            .child(icon_button(
                "player-info-btn",
                l.t("common.credits"),
                &icons::INFO,
                p,
                move |s: &mut AppState| s.navigate(Route::SongDetail(id)),
            ));
    }
    if show_volume {
        out = out.child(volume_button(state));
    }
    out.child(popover_button(
        state,
        "player-lyrics-btn",
        l.t("common.lyrics").to_string(),
        &icons::LYRICS,
        Popover::Lyrics,
        false,
    ))
    .child(popover_button(
        state,
        "player-queue-btn",
        format!("{} ({})", l.t("common.queue"), session.queue.len()),
        &icons::QUEUE,
        Popover::Queue,
        false,
    ))
    .child(popover_button(
        state,
        "player-devices-btn",
        format!(
            "{} ({})",
            l.t("desktop.player.connect_devices"),
            state.snapshot.connect.devices.len()
        ),
        &icons::DEVICES,
        Popover::Devices,
        session.active_device.is_some(),
    ))
}
