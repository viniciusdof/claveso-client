use claveso_core::format as fmt;
use claveso_core::i18n::Text;
use claveso_core::protocol::{MemberRole, Playback};
use claveso_core::{AuthState, Command, OutputKind, ProfileId};
use rune::{Align, Drag, El, Icon, Side, col, el, icon, row, text};

use crate::icons;
use crate::state::{AppState, Banner, Modal, Route, Scrub};
use crate::theme::{
    MONO_SM, Palette, RADIUS, TYPE_BODY_BOLD, TYPE_CAPTION, ThemeVariant, size, space,
};
use crate::widgets::{
    MenuItem, POPOVER_LYRICS, divider, lyrics_lines, menu_row, popover_frame, popover_header,
    popover_list, ratio_to_u64, slider, truncated_text,
};

const QUEUE_PREVIEW_LIMIT: usize = 30;
const UNMUTE_VOLUME: u8 = 80;

pub(super) fn profile(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let (user_name, server_url, account_url, active_id) = match &state.snapshot.auth {
        AuthState::SignedIn {
            profile_id, user, ..
        } => {
            let base_url = state
                .snapshot
                .profiles
                .iter()
                .find(|pr| &pr.id == profile_id)
                .map(|pr| pr.base_url.clone());
            let server_url = base_url
                .clone()
                .unwrap_or_else(|| l.t("format.connect.connected").to_string());
            let account_url = base_url.as_deref().and_then(fmt::account_url);
            (
                user.username.clone(),
                server_url,
                account_url,
                Some(profile_id),
            )
        }
        AuthState::SigningIn { .. } => (
            l.t("common.signing_in").to_string(),
            String::new(),
            None,
            None,
        ),
        AuthState::SignedOut => (
            l.t("common.not_signed_in").to_string(),
            String::new(),
            None,
            None,
        ),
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
    card.child(profile_actions(
        state,
        active_id.is_some(),
        account_url.as_deref(),
    ))
}

fn profile_actions(state: &AppState, signed_in: bool, account_url: Option<&str>) -> El {
    let p = state.palette();
    let l = state.locale();
    let item = |key, label: Text, glyph| MenuItem {
        key,
        label: label.into(),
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
                    l.t("settings.theme"),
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
                ..item("profile-settings-btn", l.t("settings.title"), &icons::GEAR)
            },
            p,
            |s: &mut AppState| s.navigate(Route::Settings),
        ));
    let actions = if let Some(url) = account_url {
        let url = url.to_owned();
        actions.child(menu_row(
            MenuItem {
                trailing: Some("↗".to_owned()),
                ..item(
                    "profile-account-btn",
                    l.t("common.account_settings"),
                    &icons::EXTERNAL_LINK,
                )
            },
            p,
            move |s: &mut AppState| {
                if let Err(err) = claveso_platform::open_browser(&url) {
                    s.banner = Some(Banner::Error(err.message(s.locale())));
                }
                s.popover = None;
            },
        ))
    } else {
        actions
    };
    let actions = actions
        .child(menu_row(
            MenuItem {
                trailing: Some("?".to_owned()),
                ..item(
                    "profile-help-btn",
                    l.t("common.keyboard_shortcuts"),
                    &icons::KEYBOARD,
                )
            },
            p,
            |s: &mut AppState| s.open_modal(Modal::Help),
        ))
        .child(divider(p))
        .child(menu_row(
            item(
                "profile-add-btn",
                l.t("common.add_profile"),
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
            ..item(
                "profile-signout-btn",
                l.t("common.sign_out"),
                &icons::SIGN_OUT,
            )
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
    let l = state.locale();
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
                    .label(l.t("common.mute"))
                    .help(l.t("desktop.volume.mute_help"))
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
                l.t("common.volume"),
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
    let l = state.locale();
    let snap = &state.snapshot;
    let connect = &snap.connect;
    let active = connect.session.active_device;
    let playing_here = active.is_some() && active == connect.device_id;
    let chosen = snap.playback.output_device.as_deref();
    let default_name = snap
        .playback
        .output_devices
        .iter()
        .find(|device| device.is_default)
        .map_or_else(String::new, |device| device.name.clone());
    let mut list = col().gap(space::XS);
    list = list
        .child(section_label(l.t("common.this_computer"), p))
        .child(device_row(
            "output-system-default".to_owned(),
            &icons::OUTPUT,
            l.t("format.output.system_default").to_string(),
            default_name,
            playing_here && chosen.is_none(),
            snap.play_here_commands(None),
            p,
        ));
    for device in snap.playback.output_devices.iter() {
        list = list.child(device_row(
            format!("output-device-{}", device.id),
            icons::output_kind(device.kind),
            device.name.clone(),
            fmt::output_detail(l, device, &snap.playback.output_devices),
            playing_here && chosen == Some(device.id.as_str()),
            snap.play_here_commands(Some(device.id.clone())),
            p,
        ));
    }
    let others = connect
        .devices
        .iter()
        .filter(|dev| Some(dev.id) != connect.device_id)
        .collect::<Vec<_>>();
    if !others.is_empty() {
        list = list.child(section_label(l.t("common.other_devices"), p));
    }
    for dev in others {
        let mut desc = vec![if dev.player {
            l.t("common.device_player").to_string()
        } else {
            l.t("common.device_remote").to_string()
        }];
        if dev.shared {
            desc.push(l.t("common.device_shared").to_string());
        }
        list = list.child(device_row(
            format!("device-{}", dev.id),
            &icons::LAPTOP,
            dev.name.clone(),
            desc.join(" · "),
            active == Some(dev.id),
            vec![Command::TransferTo { device_id: dev.id }],
            p,
        ));
    }
    list = append_jam(list, state, p);

    popover_frame(
        "devices",
        "player-devices-btn",
        Side::Top,
        Align::End,
        size::POPOVER_W,
        p,
    )
    .child(popover_header(
        state,
        "devices",
        l.t("common.devices").to_string().to_uppercase(),
    ))
    .child(now_card(state, playing_here))
    .child(popover_list(list))
    .child(divider(p))
    .child(audio_settings_link(state))
}

fn now_card(state: &AppState, playing_here: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    let snap = &state.snapshot;
    let connect = &snap.connect;
    let active = connect.session.active_device;
    let chosen = snap.playback.output_device.as_deref();
    let (now_icon, now_name) = if playing_here {
        let kind = snap
            .playback
            .output_devices
            .iter()
            .find(|device| chosen.map_or(device.is_default, |id| device.id == id))
            .map_or(OutputKind::Other, |device| device.kind);
        (
            icons::output_kind(kind),
            fmt::current_output(l, chosen, &snap.playback.output_devices),
        )
    } else {
        (
            &icons::LAPTOP,
            connect
                .devices
                .iter()
                .find(|dev| Some(dev.id) == active)
                .map_or_else(
                    || l.t("common.nothing_playing").to_string(),
                    |dev| dev.name.clone(),
                ),
        )
    };
    row()
        .key("devices-now")
        .w_full()
        .padding(space::LG)
        .gap(space::LG)
        .radius(RADIUS)
        .center_y()
        .fill(p.well)
        .child(icon(now_icon, size::ICON_LG).color(p.accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(l.t("desktop.devices.playing_on").to_string())
                        .font(MONO_SM)
                        .color(p.faint),
                )
                .child(truncated_text(now_name, TYPE_BODY_BOLD, p.accent)),
        )
}

fn audio_settings_link(state: &AppState) -> El {
    let p = state.palette();
    let label = state.locale().t("common.audio_settings").to_string();
    row()
        .key("devices-audio-settings")
        .role("button")
        .label(label.clone())
        .w_full()
        .px(space::MD)
        .py(space::SM)
        .gap(space::MD)
        .radius(RADIUS)
        .center_y()
        .on_press(|s: &mut AppState| {
            s.popover = None;
            s.navigate(Route::Settings);
        })
        .child(icon(&icons::GEAR, size::ICON_MD).color(p.soft))
        .child(text(label).font(TYPE_CAPTION).color(p.soft))
}

fn section_label(title: impl Into<String>, p: Palette) -> El {
    el().pt(space::MD).pb(space::XS).px(space::MD).child(
        text(title.into().to_uppercase())
            .font(MONO_SM)
            .color(p.faint),
    )
}

fn device_row(
    key: String,
    glyph: &'static Icon,
    title: String,
    subtitle: String,
    selected: bool,
    commands: Vec<Command>,
    p: Palette,
) -> El {
    action_row(key, glyph, title, subtitle, selected, p, move |s| {
        for command in commands.clone() {
            s.dispatch(command);
        }
        s.popover = None;
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "row builder mirrors device_row fields for interactive Jam actions"
)]
fn action_row(
    key: String,
    glyph: &'static Icon,
    title: String,
    subtitle: String,
    selected: bool,
    p: Palette,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label = title.clone();
    let mut text_col =
        col()
            .grow(1.0)
            .min_w(0.0)
            .child(truncated_text(title, TYPE_BODY_BOLD, p.fg));
    if !subtitle.is_empty() {
        text_col = text_col.child(truncated_text(subtitle, MONO_SM, p.faint));
    }
    row()
        .key(key)
        .role("button")
        .label(label)
        .w_full()
        .px(space::MD)
        .py(space::SM)
        .gap(space::MD)
        .radius(RADIUS)
        .center_y()
        .fill(if selected { p.well } else { p.panel })
        .on_press(on_press)
        .child(icon(glyph, size::ICON_LG).color(if selected { p.accent } else { p.soft }))
        .child(text_col)
        .child(if selected {
            icon(&icons::CHECK, size::ICON_SM).color(p.accent)
        } else {
            el().size(size::ICON_SM, size::ICON_SM)
        })
}

fn append_jam(mut list: El, state: &AppState, p: Palette) -> El {
    let snap = &state.snapshot;
    let l = state.locale();
    let signed_in = matches!(
        &snap.auth,
        AuthState::SignedIn { server_info, .. } if server_info.features.jam
    );
    let Some(member) = snap.current_member().filter(|_| signed_in) else {
        return list;
    };
    list = list.child(section_label(l.t("common.jam"), p));
    list = jam_invitation_rows(list, state, p);
    list = jam_member_rows(list, state, member, p);
    list
}

fn jam_invitation_rows(mut list: El, state: &AppState, p: Palette) -> El {
    let snap = &state.snapshot;
    let l = state.locale();
    for invitation in &snap.connect.invitations.received {
        let role = fmt::member_role(l, invitation.role);
        let title = l
            .t("common.jam_invited_by")
            .arg("user", &invitation.from)
            .arg("role", role)
            .to_string();
        let id = invitation.id;
        list = list.child(action_row(
            format!("jam-accept-{id}"),
            &icons::USER_PLUS,
            title,
            l.t("common.jam_accept").to_string(),
            false,
            p,
            move |s| {
                s.dispatch(Command::AcceptInvitation { id });
                s.popover = None;
            },
        ));
        let from = invitation.from.clone();
        list = list.child(action_row(
            format!("jam-decline-{id}"),
            &icons::CLOSE,
            l.t("common.jam_decline").to_string(),
            from,
            false,
            p,
            move |s| {
                s.dispatch(Command::DismissInvitation { id });
                s.popover = None;
            },
        ));
    }
    for invitation in &snap.connect.invitations.sent {
        let role = fmt::member_role(l, invitation.role);
        let title = l
            .t("common.jam_waiting")
            .arg("user", &invitation.to)
            .arg("role", role)
            .to_string();
        let id = invitation.id;
        list = list.child(action_row(
            format!("jam-sent-{id}"),
            &icons::ARTISTS,
            title,
            l.t("common.jam_cancel_invitation").to_string(),
            false,
            p,
            move |s| {
                s.dispatch(Command::DismissInvitation { id });
                s.popover = None;
            },
        ));
    }
    list
}

fn jam_member_rows(
    mut list: El,
    state: &AppState,
    member: &claveso_core::protocol::SessionMember,
    p: Palette,
) -> El {
    let snap = &state.snapshot;
    let l = state.locale();
    if member.role == MemberRole::Owner {
        list = list.child(action_row(
            "jam-invite".to_owned(),
            &icons::USER_PLUS,
            l.t("common.jam_invite").to_string(),
            String::new(),
            false,
            p,
            AppState::start_invite,
        ));
    } else {
        let host = snap
            .connect
            .session
            .members
            .first()
            .map_or("", |member| member.username.as_str());
        list = list.child(action_row(
            "jam-guest".to_owned(),
            &icons::ARTISTS,
            l.t("common.jam_guest_of").arg("host", host).to_string(),
            fmt::member_role(l, member.role),
            false,
            p,
            |_| {},
        ));
    }
    if member.role == MemberRole::Owner {
        list = jam_guest_rows(list, state, p);
        if snap.connect.session.members.len() > 1 || !snap.connect.invitations.sent.is_empty() {
            list = list.child(action_row(
                "jam-end".to_owned(),
                &icons::SIGN_OUT,
                l.t("common.jam_end").to_string(),
                String::new(),
                false,
                p,
                |s| {
                    s.dispatch(Command::EndJam);
                    s.popover = None;
                },
            ));
        }
    } else {
        list = list.child(action_row(
            "jam-leave".to_owned(),
            &icons::SIGN_OUT,
            l.t("common.jam_leave").to_string(),
            String::new(),
            false,
            p,
            |s| {
                s.dispatch(Command::LeaveJam);
                s.popover = None;
            },
        ));
    }
    list
}

fn jam_guest_rows(mut list: El, state: &AppState, p: Palette) -> El {
    let l = state.locale();
    for guest in state
        .snapshot
        .connect
        .session
        .members
        .iter()
        .filter(|member| member.role != MemberRole::Owner)
    {
        let next = if guest.role == MemberRole::Controller {
            MemberRole::Contributor
        } else {
            MemberRole::Controller
        };
        let user_id = guest.user_id;
        list = list.child(action_row(
            format!("jam-role-{user_id}"),
            &icons::ARTISTS,
            guest.username.clone(),
            fmt::member_role(l, guest.role),
            false,
            p,
            move |s| {
                s.dispatch(Command::SetMemberRole {
                    user_id,
                    role: next,
                });
                s.popover = None;
            },
        ));
        list = list.child(action_row(
            format!("jam-remove-{user_id}"),
            &icons::TRASH,
            l.t("common.jam_remove_member")
                .arg("user", &guest.username)
                .to_string(),
            String::new(),
            false,
            p,
            move |s| {
                s.dispatch(Command::RemoveMember { user_id });
                s.popover = None;
            },
        ));
    }
    list
}

pub(super) fn queue(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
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
            let title = state.resolve_track(*track_id).map_or_else(
                || l.t("common.track_number").arg("id", track_id).to_string(),
                |t| t.title.clone(),
            );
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
                            .label(l.t("common.remove_from_queue"))
                            .help(l.t("common.remove_from_queue"))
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
    .child(popover_header(
        state,
        "queue",
        l.t("common.up_next").to_string().to_uppercase(),
    ))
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
    .child(popover_header(
        state,
        "lyrics",
        state
            .locale()
            .t("common.synced_lyrics")
            .to_string()
            .to_uppercase(),
    ))
    .child(popover_list(lyrics_lines(
        state,
        "popover-lyrics",
        state.snapshot.now_playing.lyrics.as_ref(),
        POPOVER_LYRICS,
    )))
}
