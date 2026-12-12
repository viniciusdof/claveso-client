use claveso_core::format as fmt;
use claveso_core::{AuthState, Command};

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
    let connect = &state.snapshot.connect;
    let active = connect.session.active_device;
    let rows = connect
        .devices
        .iter()
        .map(|dev| {
            let is_active = active == Some(dev.id);
            let mut desc = vec![if is_active { "● Active" } else { "Available" }];
            if connect.device_id == Some(dev.id) {
                desc.push("This device");
            }
            desc.push(if dev.player { "Player" } else { "Remote" });
            if dev.shared {
                desc.push("Shared");
            }
            Row::new(
                format!("{} {}", marker(is_active), dev.name),
                desc.join(" · "),
                Action::Commands(vec![Command::TransferTo { device_id: dev.id }]),
            )
        })
        .collect();
    OverlayView::list(
        " Connect Devices ",
        "[Enter] Transfer playback  [D / Esc] Close",
        rows,
    )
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
        "[- / =] ±5%  [Enter] Set  [V / Esc] Close",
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
