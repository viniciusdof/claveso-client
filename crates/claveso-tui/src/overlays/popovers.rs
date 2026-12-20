use claveso_core::format as fmt;
use claveso_core::protocol::MemberRole;
use claveso_core::{AppSnapshot, AuthState, Command};

use super::{OverlayBody, OverlayView};
use crate::screens::song::lyrics_rows;
use crate::screens::{Action, Row, marker};
use crate::state::{AppState, Modal, Route};

const QUEUE_PREVIEW_LIMIT: usize = 30;
const UNMUTE_VOLUME: u8 = 80;

pub(super) fn lyrics(state: &AppState) -> OverlayView {
    let snap = &state.snapshot;
    let l = snap.ui.locale();
    let title = snap.now_playing.track.as_ref().map_or_else(
        || l.t("common.no_track_playing").to_string(),
        |t| t.title.clone(),
    );
    let (rows, highlight) = lyrics_rows(
        l,
        snap.now_playing.lyrics.as_ref(),
        Some(snap.current_position_ms().unwrap_or(0)),
    );
    OverlayView {
        title: format!(" {} — {title} ", l.t("common.synced_lyrics")),
        hint: format!(
            "[Enter] {}  [L / Esc] {}",
            l.t("tui.hint.seek_to_line"),
            l.t("common.close")
        ),
        body: OverlayBody::List { rows, highlight },
    }
}

pub(super) fn queue(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let session = &state.snapshot.connect.session;
    let current = session.playback.index();
    let rows = session
        .queue
        .iter()
        .take(QUEUE_PREVIEW_LIMIT)
        .enumerate()
        .map(|(idx, track_id)| {
            let (title, desc) = state.resolve_track(*track_id).map_or_else(
                || {
                    (
                        l.t("common.track_number").arg("id", track_id).to_string(),
                        String::new(),
                    )
                },
                |t| (t.title.clone(), fmt::artists(l, &t.artists)),
            );
            let mark = if current == Some(idx) { "▸" } else { " " };
            Row::new(
                format!("{mark} {:>2} {title}", idx + 1),
                desc,
                Action::command(Command::SkipTo { index: idx }),
            )
            .track(*track_id)
            .queue_index(idx)
        })
        .collect();
    OverlayView {
        title: format!(" {} ({}) ", l.t("common.up_next"), session.queue.len()),
        hint: format!(
            "[Enter] {}  [d] {}  [Q / Esc] {}",
            l.t("tui.hint.jump"),
            l.t("common.remove"),
            l.t("common.close")
        ),
        body: OverlayBody::List {
            rows,
            highlight: current,
        },
    }
}

pub(super) fn devices(state: &AppState) -> OverlayView {
    let snap = &state.snapshot;
    let l = snap.ui.locale();
    let connect = &snap.connect;
    let active = connect.session.active_device;
    let playing_here = active.is_some() && active == connect.device_id;
    let playing_on = |name: &str| l.t("common.playing_on").arg("device", name).to_string();
    let playing_on = if playing_here {
        playing_on(&fmt::current_output(
            l,
            snap.playback.output_device.as_deref(),
            &snap.playback.output_devices,
        ))
    } else {
        connect
            .devices
            .iter()
            .find(|dev| Some(dev.id) == active)
            .map_or_else(
                || l.t("common.nothing_playing").to_string(),
                |dev| playing_on(&dev.name),
            )
    };
    let mut rows = vec![Row::new(playing_on, "", Action::None)];
    if !state.remote_mode {
        rows.push(Row::new(l.t("common.this_computer"), "", Action::None));
        rows.extend(local_output_rows(snap, playing_here));
    }
    rows.push(Row::new(l.t("common.other_devices"), "", Action::None));
    rows.extend(
        connect
            .devices
            .iter()
            .filter(|dev| Some(dev.id) != connect.device_id)
            .map(|dev| {
                let is_active = active == Some(dev.id);
                let mut desc = vec![if dev.player {
                    l.t("common.device_player").to_string()
                } else {
                    l.t("common.device_remote").to_string()
                }];
                if dev.shared {
                    desc.push(l.t("common.device_shared").to_string());
                }
                Row::new(
                    format!("  {} {}", marker(is_active), dev.name),
                    desc.join(" · "),
                    Action::command(Command::TransferTo { device_id: dev.id }),
                )
            }),
    );
    rows.extend(jam_rows(state));
    rows.push(Row::new(
        l.t("common.audio_settings"),
        "",
        Action::Go(Route::Settings),
    ));
    OverlayView::list(
        format!(" {} ", l.t("common.devices")),
        format!(
            "[Enter] {}  [D / Esc] {}",
            l.t("common.play_here"),
            l.t("common.close")
        ),
        rows,
    )
}

fn jam_rows(state: &AppState) -> Vec<Row> {
    let snap = &state.snapshot;
    let l = snap.ui.locale();
    let signed_in = matches!(
        &snap.auth,
        AuthState::SignedIn { server_info, .. } if server_info.features.jam
    );
    let Some(member) = snap.current_member().filter(|_| signed_in) else {
        return Vec::new();
    };
    let mut rows = vec![Row::new(l.t("common.jam"), "", Action::None)];
    jam_invitation_rows(snap, l, &mut rows);
    jam_member_rows(snap, l, member, &mut rows);
    rows
}

fn jam_invitation_rows(snap: &AppSnapshot, l: claveso_core::i18n::Locale, rows: &mut Vec<Row>) {
    for invitation in &snap.connect.invitations.received {
        let role = fmt::member_role(l, invitation.role);
        let id = invitation.id;
        rows.push(Row::new(
            format!(
                "  {} {}",
                l.t("common.jam_invited_by")
                    .arg("user", &invitation.from)
                    .arg("role", role),
                l.t("common.jam_accept")
            ),
            l.t("common.jam_decline"),
            Action::command(Command::AcceptInvitation { id }),
        ));
        let from = invitation.from.clone();
        rows.push(Row::new(
            format!("  ✕ {} {}", l.t("common.jam_decline"), from),
            "",
            Action::command(Command::DismissInvitation { id }),
        ));
    }
    for invitation in &snap.connect.invitations.sent {
        let role = fmt::member_role(l, invitation.role);
        let id = invitation.id;
        rows.push(Row::new(
            format!(
                "  {}",
                l.t("common.jam_waiting")
                    .arg("user", &invitation.to)
                    .arg("role", role)
            ),
            l.t("common.jam_cancel_invitation"),
            Action::command(Command::DismissInvitation { id }),
        ));
    }
}

fn jam_member_rows(
    snap: &AppSnapshot,
    l: claveso_core::i18n::Locale,
    member: &claveso_core::protocol::SessionMember,
    rows: &mut Vec<Row>,
) {
    if member.role == MemberRole::Owner {
        rows.push(Row::new(
            format!("  + {}", l.t("common.jam_invite")),
            "",
            Action::Modal(Modal::Invite),
        ));
    } else {
        let host = snap
            .connect
            .session
            .members
            .first()
            .map_or("", |member| member.username.as_str());
        rows.push(Row::new(
            format!("  {}", l.t("common.jam_guest_of").arg("host", host)),
            fmt::member_role(l, member.role),
            Action::None,
        ));
    }
    if member.role == MemberRole::Owner {
        for guest in snap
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
            rows.push(Row::new(
                format!("  {} · {}", guest.username, fmt::member_role(l, guest.role)),
                "",
                Action::command(Command::SetMemberRole {
                    user_id,
                    role: next,
                }),
            ));
            rows.push(Row::new(
                format!(
                    "  ✕ {}",
                    l.t("common.jam_remove_member").arg("user", &guest.username)
                ),
                "",
                Action::command(Command::RemoveMember { user_id }),
            ));
        }
    }
    if member.role == MemberRole::Owner {
        if snap.connect.session.members.len() > 1 || !snap.connect.invitations.sent.is_empty() {
            rows.push(Row::new(
                format!("  {} {}", marker(false), l.t("common.jam_end")),
                "",
                Action::command(Command::EndJam),
            ));
        }
    } else {
        rows.push(Row::new(
            format!("  {} {}", marker(false), l.t("common.jam_leave")),
            "",
            Action::command(Command::LeaveJam),
        ));
    }
}

fn local_output_rows(snap: &AppSnapshot, playing_here: bool) -> Vec<Row> {
    let l = snap.ui.locale();
    let chosen = snap.playback.output_device.as_deref();
    let default_name = snap
        .playback
        .output_devices
        .iter()
        .find(|device| device.is_default)
        .map_or("", |device| device.name.as_str());
    let selected = |device: Option<&str>| playing_here && chosen == device;
    std::iter::once(Row::new(
        format!(
            "  {} {}",
            marker(selected(None)),
            l.t("format.output.system_default")
        ),
        default_name,
        Action::Commands(snap.play_here_commands(None)),
    ))
    .chain(snap.playback.output_devices.iter().map(|device| {
        Row::new(
            format!("  {} {}", marker(selected(Some(&device.id))), device.name),
            fmt::output_detail(l, device, &snap.playback.output_devices),
            Action::Commands(snap.play_here_commands(Some(device.id.clone()))),
        )
    }))
    .collect()
}

pub(super) fn volume(state: &AppState) -> OverlayView {
    let l = state.snapshot.ui.locale();
    let volume = state.snapshot.connect.session.volume;
    let mut rows = vec![Row::new(
        if volume == 0 {
            l.t("common.unmute")
        } else {
            l.t("common.mute")
        },
        "",
        Action::command(Command::SetVolume {
            volume: if volume == 0 { UNMUTE_VOLUME } else { 0 },
        }),
    )];
    rows.extend([25_u8, 50, 75, 100].map(|level| {
        Row::new(
            format!("{} {level}%", marker(volume == level)),
            "",
            Action::command(Command::SetVolume { volume: level }),
        )
    }));
    OverlayView::list(
        format!(" {} {volume}% ", l.t("common.volume")),
        format!(
            "[- / =] ±{}%  [Enter] {}  [V / Esc] {}",
            state.snapshot.ui.volume_step,
            l.t("tui.hint.set"),
            l.t("common.close")
        ),
        rows,
    )
}

pub(super) fn profile(state: &AppState) -> OverlayView {
    let snap = &state.snapshot;
    let l = snap.ui.locale();
    let (user, server, account, active) = match &snap.auth {
        AuthState::SignedIn {
            profile_id, user, ..
        } => {
            let base_url = snap
                .profiles
                .iter()
                .find(|p| &p.id == profile_id)
                .map(|p| p.base_url.clone());
            let server = base_url
                .clone()
                .unwrap_or_else(|| l.t("format.connect.connected").to_string());
            let account = base_url.as_deref().and_then(fmt::account_url);
            (user.username.clone(), server, account, Some(profile_id))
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
    let mut rows = vec![
        Row::new(
            l.t("settings.theme"),
            state.theme.label(),
            Action::command(Command::ToggleTheme),
        ),
        Row::new(l.t("settings.title"), "", Action::Go(Route::Settings)),
        Row::new(
            l.t("common.keyboard_shortcuts"),
            "?",
            Action::Modal(Modal::Help),
        ),
    ];
    if let Some(url) = account {
        rows.push(Row::new(l.t("common.account_settings"), url, Action::None));
    }
    if snap.profiles.len() > 1 {
        rows.extend(snap.profiles.iter().map(|profile| {
            Row::new(
                format!("{} {}", marker(active == Some(&profile.id)), profile.label),
                profile.base_url.clone(),
                Action::command(Command::SelectProfile {
                    profile_id: profile.id.clone(),
                }),
            )
        }));
    }
    rows.push(Row::new(
        format!("+ {}", l.t("common.add_profile")),
        "",
        Action::Modal(Modal::SignIn),
    ));
    if active.is_some() {
        rows.push(Row::new(
            l.t("common.sign_out"),
            "",
            Action::command(Command::SignOut),
        ));
    }
    OverlayView::list(
        format!(" {user} "),
        format!("{server}  [P / Esc] {}", l.t("common.close")),
        rows,
    )
}
