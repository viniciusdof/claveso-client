use claveso_core::format as fmt;
use claveso_core::{AppSnapshot, AuthState, Command};

use super::{OverlayBody, OverlayView};
use crate::screens::song::lyrics_rows;
use crate::screens::{Action, Row, marker};
use crate::state::{AppState, Modal, Route};

const QUEUE_PREVIEW_LIMIT: usize = 30;
const UNMUTE_VOLUME: u8 = 80;

pub(super) fn lyrics(state: &AppState) -> OverlayView {
    let snap = &state.snapshot;
    let title = snap
        .now_playing
        .track
        .as_ref()
        .map_or("No track playing", |t| t.title.as_str());
    let (rows, highlight) = lyrics_rows(
        snap.now_playing.lyrics.as_ref(),
        Some(snap.current_position_ms().unwrap_or(0)),
    );
    OverlayView {
        title: format!(" Synced Lyrics — {title} "),
        hint: "[Enter] Seek to line  [L / Esc] Close".to_owned(),
        body: OverlayBody::List { rows, highlight },
    }
}

pub(super) fn queue(state: &AppState) -> OverlayView {
    let session = &state.snapshot.connect.session;
    let current = session.playback.index();
    let rows = session
        .queue
        .iter()
        .take(QUEUE_PREVIEW_LIMIT)
        .enumerate()
        .map(|(idx, track_id)| {
            let (title, desc) = state.resolve_track(*track_id).map_or_else(
                || (format!("Track #{track_id}"), String::new()),
                |t| (t.title.clone(), fmt::artists(&t.artists)),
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
        title: format!(" Up Next in Queue ({}) ", session.queue.len()),
        hint: "[Enter] Jump  [d] Remove  [Q / Esc] Close".to_owned(),
        body: OverlayBody::List {
            rows,
            highlight: current,
        },
    }
}

pub(super) fn devices(state: &AppState) -> OverlayView {
    let snap = &state.snapshot;
    let connect = &snap.connect;
    let active = connect.session.active_device;
    let playing_here = active.is_some() && active == connect.device_id;
    let playing_on = if playing_here {
        format!(
            "Playing on: {}",
            fmt::current_output(
                snap.playback.output_device.as_deref(),
                &snap.playback.output_devices,
            )
        )
    } else {
        connect
            .devices
            .iter()
            .find(|dev| Some(dev.id) == active)
            .map_or_else(
                || "Nothing playing".to_owned(),
                |dev| format!("Playing on: {}", dev.name),
            )
    };
    let mut rows = vec![Row::new(playing_on, "", Action::None)];
    if !state.remote_mode {
        rows.push(Row::new("This computer", "", Action::None));
        rows.extend(local_output_rows(snap, playing_here));
    }
    rows.push(Row::new("Other devices", "", Action::None));
    rows.extend(
        connect
            .devices
            .iter()
            .filter(|dev| Some(dev.id) != connect.device_id)
            .map(|dev| {
                let is_active = active == Some(dev.id);
                let mut desc = vec![if dev.player { "Player" } else { "Remote" }];
                if dev.shared {
                    desc.push("Shared");
                }
                Row::new(
                    format!("  {} {}", marker(is_active), dev.name),
                    desc.join(" · "),
                    Action::command(Command::TransferTo { device_id: dev.id }),
                )
            }),
    );
    rows.push(Row::new("Audio settings", "", Action::Go(Route::Settings)));
    OverlayView::list(" Devices ", "[Enter] Play here  [D / Esc] Close", rows)
}

fn local_output_rows(snap: &AppSnapshot, playing_here: bool) -> Vec<Row> {
    let chosen = snap.playback.output_device.as_deref();
    let default_name = snap
        .playback
        .output_devices
        .iter()
        .find(|device| device.is_default)
        .map_or("", |device| device.name.as_str());
    let selected = |device: Option<&str>| playing_here && chosen == device;
    std::iter::once(Row::new(
        format!("  {} System default", marker(selected(None))),
        default_name,
        Action::Commands(snap.play_here_commands(None)),
    ))
    .chain(snap.playback.output_devices.iter().map(|device| {
        Row::new(
            format!("  {} {}", marker(selected(Some(&device.id))), device.name),
            fmt::output_detail(device, &snap.playback.output_devices),
            Action::Commands(snap.play_here_commands(Some(device.id.clone()))),
        )
    }))
    .collect()
}

pub(super) fn volume(state: &AppState) -> OverlayView {
    let volume = state.snapshot.connect.session.volume;
    let mut rows = vec![Row::new(
        if volume == 0 { "Unmute" } else { "Mute" },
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
        format!(" Volume {volume}% "),
        format!(
            "[- / =] ±{}%  [Enter] Set  [V / Esc] Close",
            state.snapshot.ui.volume_step
        ),
        rows,
    )
}

pub(super) fn profile(state: &AppState) -> OverlayView {
    let snap = &state.snapshot;
    let (user, server, active) = match &snap.auth {
        AuthState::SignedIn {
            profile_id, user, ..
        } => {
            let url = snap
                .profiles
                .iter()
                .find(|p| &p.id == profile_id)
                .map_or("Connected", |p| p.base_url.as_str());
            (user.username.clone(), url.to_owned(), Some(profile_id))
        }
        AuthState::SigningIn { .. } => ("Signing in...".to_owned(), String::new(), None),
        AuthState::SignedOut => ("Not signed in".to_owned(), String::new(), None),
    };
    let mut rows = vec![
        Row::new(
            "Theme",
            state.theme.label(),
            Action::command(Command::ToggleTheme),
        ),
        Row::new("Settings", "", Action::Go(Route::Settings)),
        Row::new("Keyboard Shortcuts", "?", Action::Modal(Modal::Help)),
    ];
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
        "+ Add / Sign In Profile",
        "",
        Action::Modal(Modal::SignIn),
    ));
    if active.is_some() {
        rows.push(Row::new("Sign Out", "", Action::command(Command::SignOut)));
    }
    OverlayView::list(
        format!(" {user} "),
        format!("{server}  [P / Esc] Close"),
        rows,
    )
}
