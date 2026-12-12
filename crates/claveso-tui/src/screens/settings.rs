use claveso_core::format as fmt;
use claveso_core::{AppSnapshot, AudioQuality, AuthState, Command, ReplayGainMode};

use super::{Action, Row, ScreenView, marker};
use crate::state::AppState;
use crate::theme::ThemeVariant;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let snap = &state.snapshot;
    let playback = &snap.playback;
    let mut out = ScreenView::new(
        "Settings",
        "Audio playback, appearance, and Connect sync preferences.",
    );
    let mut qualities = vec![("Original".to_owned(), AudioQuality::Original)];
    if let AuthState::SignedIn { server_info, .. } = &snap.auth {
        qualities.extend(server_info.transcode_profiles.iter().map(|profile| {
            (
                fmt::transcode_profile(profile),
                AudioQuality::Transcode {
                    profile: profile.id.clone(),
                },
            )
        }));
    }
    out.rows
        .extend(qualities.into_iter().map(|(label, quality)| {
            Row::new(
                format!(
                    "{} Quality: {label}",
                    marker(playback.audio_quality == quality)
                ),
                "",
                Action::command(Command::SetAudioQuality { quality }),
            )
        }));
    out.rows.extend(
        [
            ReplayGainMode::Off,
            ReplayGainMode::Track,
            ReplayGainMode::Album,
        ]
        .map(|mode| {
            Row::new(
                format!(
                    "{} ReplayGain: {}",
                    marker(playback.replay_gain_mode == mode),
                    fmt::replay_gain_mode(mode)
                ),
                "",
                Action::command(Command::SetReplayGain {
                    mode,
                    preamp_db: playback.preamp_db,
                }),
            )
        }),
    );
    let preamp_db = playback.preamp_db;
    out.rows.extend(preamp_rows(preamp_db));
    out.rows
        .extend([ThemeVariant::Dark, ThemeVariant::Light].map(|variant| {
            Row::new(
                format!(
                    "{} Theme: {}",
                    marker(state.theme == variant),
                    variant.label()
                ),
                "",
                Action::command(Command::SetTheme { variant }),
            )
        }));
    let connect = &snap.connect;
    let device = connect
        .devices
        .iter()
        .find(|d| Some(d.id) == connect.session.active_device)
        .map_or("None", |d| d.name.as_str());
    out.rows.push(Row::new(
        format!("Connect Status: {}", fmt::connect_status(connect.status)),
        "",
        Action::None,
    ));
    out.rows.push(Row::new(
        format!("Active Device: {device}"),
        "",
        Action::None,
    ));
    out.rows.push(Row::new(
        format!(
            "Offline History Queue: {} pending listens",
            snap.pending_history_count
        ),
        "Enter to flush now",
        Action::command(Command::FlushHistory),
    ));
    out.rows.extend(version_rows(snap));
    out
}

fn version_rows(snap: &AppSnapshot) -> Vec<Row> {
    let server = match &snap.auth {
        AuthState::SignedIn { server_info, .. } => {
            format!("claveso-server {}", server_info.version)
        }
        _ => "not signed in".to_owned(),
    };
    vec![
        Row::new(
            format!("Client: claveso-tui {}", env!("CARGO_PKG_VERSION")),
            "",
            Action::None,
        ),
        Row::new(format!("Server: {server}"), "", Action::None),
    ]
}

fn preamp_rows(preamp_db: f64) -> Vec<Row> {
    [-1.0_f64, 1.0]
        .into_iter()
        .map(|delta| {
            Row::new(
                format!("Preamp {delta:+} dB"),
                format!("Current: {preamp_db:+.1} dB"),
                Action::command(Command::AdjustPreamp { delta_db: delta }),
            )
        })
        .collect()
}
