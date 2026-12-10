use claveso_core::protocol::Playback;
use claveso_core::{AuthState, Command, ProfileId};
use rune::{Align, Drag, El, Side, col, el, icon, row, text};

use crate::icons;
use crate::state::{AppState, Modal, Route, Scrub};
use crate::theme::{MONO_SM, RADIUS, TYPE_BODY_BOLD, TYPE_CAPTION, ThemeVariant, size, space};
use crate::widgets::{
    MenuItem, POPOVER_LYRICS, divider, lyrics_lines, menu_row, popover_frame, popover_header,
    popover_list, ratio_to_u64, slider, truncated_text,
};

const QUEUE_PREVIEW_LIMIT: usize = 30;
const UNMUTE_VOLUME: u8 = 80;

pub(super) fn profile(state: &AppState) -> El {
    let p = state.palette();
    let (user_name, server_url, active_id) = match &state.snapshot.auth {
        AuthState::SignedIn {
            profile_id, user, ..
        } => {
            let url = state
                .snapshot
                .profiles
                .iter()
                .find(|pr| &pr.id == profile_id)
                .map_or("Connected", |pr| pr.base_url.as_str());
            (user.username.clone(), url.to_owned(), Some(profile_id))
        }
        AuthState::SigningIn { .. } => ("Signing in...".to_owned(), String::new(), None),
        AuthState::SignedOut => ("Not signed in".to_owned(), String::new(), None),
    };

    let mut card = popover_frame(
        "profile",
        "top-profile",
        Side::Bottom,
        Align::End,
        size::POPOVER_SM_W,
        p,
    )
    .child(
        col()
            .w_full()
            .gap(space::XS)
            .child(text(user_name).font(TYPE_BODY_BOLD).color(p.fg).truncate())
            .child(text(server_url).font(MONO_SM).color(p.faint).truncate()),
    )
    .child(divider(p));
    if state.snapshot.profiles.len() > 1 {
        card = card
            .child(profile_switcher(state, active_id))
            .child(divider(p));
    }
    card.child(profile_actions(state, active_id.is_some()))
}

fn profile_actions(state: &AppState, signed_in: bool) -> El {
    let p = state.palette();
    let item = |key, label, glyph| MenuItem {
        key,
        label,
        glyph,
        trailing: None,
        danger: false,
        active: false,
    };
    let actions = col()
        .gap(space::SM)
        .child(menu_row(
            MenuItem {
                trailing: Some(state.theme.variant.label().to_owned()),
                ..item(
                    "profile-theme-btn",
                    "Theme",
                    match state.theme.variant {
                        ThemeVariant::Dark => &icons::MOON,
                        ThemeVariant::Light => &icons::SUN,
                    },
                )
            },
            p,
            AppState::toggle_theme,
        ))
        .child(menu_row(
            MenuItem {
                active: state.route == Route::Settings,
                ..item("profile-settings-btn", "Settings", &icons::GEAR)
            },
            p,
            |s: &mut AppState| s.navigate(Route::Settings),
        ))
        .child(menu_row(
            MenuItem {
                trailing: Some("?".to_owned()),
                ..item("profile-help-btn", "Keyboard Shortcuts", &icons::KEYBOARD)
            },
            p,
            |s: &mut AppState| s.open_modal(Modal::Help),
        ))
        .child(divider(p))
        .child(menu_row(
            item(
                "profile-add-btn",
                "Add / Sign In Profile",
                &icons::USER_PLUS,
            ),
            p,
            |s: &mut AppState| s.open_modal(Modal::SignIn),
        ));
    if !signed_in {
        return actions;
    }
    actions.child(menu_row(
        MenuItem {
            danger: true,
            ..item("profile-signout-btn", "Sign Out", &icons::SIGN_OUT)
        },
        p,
        |s: &mut AppState| {
            s.dispatch(Command::SignOut);
            s.popover = None;
        },
    ))
}

fn profile_switcher(state: &AppState, active_id: Option<&ProfileId>) -> El {
    let p = state.palette();
    state
        .snapshot
        .profiles
        .iter()
        .fold(col().gap(space::SM), |acc, profile| {
            let pid = profile.id.clone();
            let is_active = active_id == Some(&pid);
            acc.child(
                row()
                    .key(format!("profile-switch-{}", pid.as_str()))
                    .role("button")
                    .label(profile.label.clone())
                    .w_full()
                    .px(space::MD)
                    .py(space::SM)
                    .gap(space::MD)
                    .radius(RADIUS)
                    .center_y()
                    .justify_between()
                    .fill(if is_active { p.well } else { p.panel })
                    .on_press(move |s: &mut AppState| {
                        s.dispatch(Command::SelectProfile {
                            profile_id: pid.clone(),
                        });
                        s.popover = None;
                    })
                    .child(
                        text(profile.label.clone())
                            .font(TYPE_CAPTION)
                            .color(if is_active { p.accent } else { p.fg })
                            .truncate(),
                    )
                    .child(if is_active {
                        icon(&icons::CHECK, size::ICON_XS).color(p.accent)
                    } else {
                        el().size(size::ICON_XS, size::ICON_XS)
                    }),
            )
        })
}

pub(super) fn volume(state: &AppState) -> El {
    let p = state.palette();
    let volume = match state.scrub {
        Some((Scrub::Volume, ratio)) => u8::try_from(ratio_to_u64(ratio, 100)).unwrap_or(100),
        _ => state.snapshot.connect.session.volume,
    };
    let vol_icon = if volume == 0 {
        &icons::VOLUME_MUTE
    } else {
        &icons::VOLUME
    };
    popover_frame(
        "volume",
        "player-volume-btn",
        Side::Top,
        Align::Center,
        size::POPOVER_VOL_W,
        p,
    )
    .px(space::LG)
    .py(space::MD)
    .child(
        row()
            .w_full()
            .gap(space::MD)
            .center_y()
            .child(
                el().key("vol-mute-btn")
                    .role("button")
                    .label("Mute")
                    .help("Mute / Unmute")
                    .size(size::ICON_BUTTON_SM, size::ICON_BUTTON_SM)
                    .radius(RADIUS)
                    .center()
                    .on_press(move |s: &mut AppState| {
                        s.dispatch(Command::SetVolume {
                            volume: if volume == 0 { UNMUTE_VOLUME } else { 0 },
                        });
                    })
                    .child(icon(vol_icon, size::ICON_MD).color(if volume == 0 {
                        p.faint
                    } else {
                        p.soft
                    })),
            )
            .child(slider(
                "vol-slider",
                "Volume",
                f32::from(volume) / 100.0,
                p,
                |s: &mut AppState, d: &mut Drag, _| {
                    if let Some(ratio) = s.scrub_drag(Scrub::Volume, d) {
                        let volume = u8::try_from(ratio_to_u64(ratio, 100)).unwrap_or(100);
                        s.dispatch(Command::SetVolume { volume });
                    }
                },
            ))
            .child(
                el().w(size::CONTROL)
                    .justify_end()
                    .child(text(format!("{volume}%")).font(MONO_SM).color(p.soft)),
            ),
    )
}

pub(super) fn devices(state: &AppState) -> El {
    let p = state.palette();
    let active_id = state.snapshot.connect.session.active_device;
    let items = state
        .snapshot
        .connect
        .devices
        .iter()
        .fold(col().gap(space::MD), |acc, dev| {
            let dev_id = dev.id;
            let is_active = active_id == Some(dev_id);
            acc.child(
                row()
                    .key(format!("device-{dev_id}"))
                    .role("button")
                    .label(dev.name.clone())
                    .w_full()
                    .px(space::LG)
                    .py(space::MD)
                    .gap(space::MD)
                    .radius(RADIUS)
                    .fill(if is_active { p.well } else { p.panel })
                    .border(size::HAIRLINE, if is_active { p.accent } else { p.line })
                    .justify_between()
                    .center_y()
                    .on_press(move |s: &mut AppState| {
                        s.dispatch(Command::TransferTo { device_id: dev_id });
                        s.popover = None;
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(truncated_text(dev.name.clone(), TYPE_BODY_BOLD, p.fg))
                            .child(
                                text(if is_active { "● Active" } else { "Available" })
                                    .font(MONO_SM)
                                    .color(if is_active { p.ok } else { p.faint }),
                            ),
                    )
                    .child(
                        text(if is_active { "Playing" } else { "Transfer" })
                            .font(MONO_SM)
                            .color(p.soft),
                    ),
            )
        });
    popover_frame(
        "devices",
        "player-devices-btn",
        Side::Top,
        Align::End,
        size::POPOVER_W,
        p,
    )
    .child(popover_header("devices", "CONNECT DEVICES", p))
    .child(popover_list(items))
}

pub(super) fn queue(state: &AppState) -> El {
    let p = state.palette();
    let session = &state.snapshot.connect.session;
    let current_idx = match session.playback {
        Playback::Playing { index, .. }
        | Playback::Paused { index, .. }
        | Playback::Buffering { index, .. } => Some(index),
        Playback::Stopped => None,
    };
    let items = session
        .queue
        .iter()
        .take(QUEUE_PREVIEW_LIMIT)
        .enumerate()
        .fold(col().gap(space::SM), |acc, (idx, track_id)| {
            let is_current = current_idx == Some(idx);
            let title = state
                .resolve_track(*track_id)
                .map_or_else(|| format!("Track #{track_id}"), |t| t.title.clone());
            let tone = p.fg;
            acc.child(
                row()
                    .key(format!("queue-item-{idx}"))
                    .role("button")
                    .label(title.clone())
                    .w_full()
                    .px(space::MD)
                    .py(space::SM)
                    .gap(space::MD)
                    .radius(RADIUS)
                    .center_y()
                    .justify_between()
                    .fill(if is_current { p.well } else { p.panel })
                    .on_press(move |s: &mut AppState| s.dispatch(Command::SkipTo { index: idx }))
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(space::MD)
                            .center_y()
                            .child(
                                text((idx + 1).to_string())
                                    .font(MONO_SM)
                                    .color(if is_current { p.accent } else { p.faint }),
                            )
                            .child(truncated_text(title, TYPE_CAPTION, tone)),
                    )
                    .child(
                        el().key(format!("queue-rm-{idx}"))
                            .role("button")
                            .label("Remove from Queue")
                            .help("Remove from queue")
                            .on_press(move |s: &mut AppState| {
                                s.dispatch(Command::RemoveFromQueue { index: idx });
                            })
                            .child(icon(&icons::TRASH, size::ICON_SM).color(p.faint)),
                    ),
            )
        });
    popover_frame(
        "queue",
        "player-queue-btn",
        Side::Top,
        Align::End,
        size::POPOVER_W,
        p,
    )
    .child(popover_header("queue", "UP NEXT IN QUEUE", p))
    .child(popover_list(items))
}

pub(super) fn lyrics(state: &AppState) -> El {
    let p = state.palette();
    popover_frame(
        "lyrics",
        "player-lyrics-btn",
        Side::Top,
        Align::End,
        size::POPOVER_W,
        p,
    )
    .child(popover_header("lyrics", "SYNCED LYRICS", p))
    .child(popover_list(lyrics_lines(
        state,
        "popover-lyrics",
        state.snapshot.now_playing.lyrics.as_ref(),
        POPOVER_LYRICS,
    )))
}
