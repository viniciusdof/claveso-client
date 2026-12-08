use claveso_core::format as fmt;
use claveso_core::{AudioQuality, AuthState, Command, ReplayGainMode};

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
    out.rows
        .extend([ThemeVariant::Dark, ThemeVariant::Light].map(|variant| {
            Row::new(
                format!(
                    "{} Theme: {}",
                    marker(state.theme == variant),
                    variant.label()
                ),
                "",
                Action::Theme(variant),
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
    out
}
