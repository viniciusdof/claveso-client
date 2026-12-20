use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::{
    AppSnapshot, AudioQuality, AuthState, CACHE_LIMIT_CHOICES_MB, Command, ReplayGainMode,
};

use super::{Action, Row, ScreenView, marker};
use crate::state::AppState;
use crate::theme::ThemeVariant;

pub(crate) fn view(state: &AppState) -> ScreenView {
    let snap = &state.snapshot;
    let playback = &snap.playback;
    let l = snap.ui.locale();
    let mut out = ScreenView::new(l.t("settings.title"), l.t("settings.subtitle"));
    let mut qualities = vec![(l.t("settings.original").to_string(), AudioQuality::Original)];
    if let AuthState::SignedIn { server_info, .. } = &snap.auth {
        if server_info.features.transcoding {
            qualities.push((l.t("format.auto").to_string(), AudioQuality::Auto));
        }
        qualities.extend(server_info.transcode_profiles.iter().map(|profile| {
            (
                fmt::transcode_profile(profile),
                AudioQuality::Transcode {
                    profile: profile.id.clone(),
                },
            )
        }));
    }
    let quality = l.t("settings.quality");
    out.rows
        .extend(qualities.into_iter().map(|(label, choice)| {
            Row::new(
                format!(
                    "{} {quality}: {label}",
                    marker(playback.audio_quality == choice)
                ),
                "",
                Action::command(Command::SetAudioQuality { quality: choice }),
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
                    fmt::replay_gain_mode(l, mode)
                ),
                "",
                Action::command(Command::SetReplayGain {
                    mode,
                    preamp_db: playback.preamp_db,
                }),
            )
        }),
    );
    out.rows.extend(preamp_rows(l, playback.preamp_db));
    let theme = l.t("settings.theme");
    out.rows
        .extend([ThemeVariant::Dark, ThemeVariant::Light].map(|variant| {
            Row::new(
                format!(
                    "{} {theme}: {}",
                    marker(state.theme == variant),
                    variant.label()
                ),
                "",
                Action::command(Command::SetTheme { variant }),
            )
        }));
    out.rows.extend(language_rows(snap));
    out.rows.extend(waveform_rows(snap));
    let connect = &snap.connect;
    let no_device = l.t("settings.no_device").to_string();
    let device = connect
        .devices
        .iter()
        .find(|d| Some(d.id) == connect.session.active_device)
        .map_or(no_device.as_str(), |d| d.name.as_str());
    out.rows.push(Row::new(
        format!(
            "{}: {}",
            l.t("settings.connect_status"),
            fmt::connect_status(l, connect.status)
        ),
        "",
        Action::None,
    ));
    out.rows.push(Row::new(
        format!("{}: {device}", l.t("settings.active_device")),
        "",
        Action::None,
    ));
    out.rows.push(Row::new(
        format!(
            "{}: {}",
            l.t("settings.history_queue"),
            l.count("settings.pending_listens", snap.pending_history_count)
        ),
        l.t("settings.flush_hint"),
        Action::command(Command::FlushHistory),
    ));
    out.rows.extend(cache_rows(snap));
    out.rows.extend(version_rows(snap));
    out
}

fn language_rows(snap: &AppSnapshot) -> Vec<Row> {
    let ui = snap.ui;
    let locale = ui.locale();
    let title = locale.t("settings.language");
    let system = locale
        .t("settings.language_system")
        .arg("language", ui.system_locale.native_name());
    std::iter::once((system.to_string(), None))
        .chain(
            Locale::ALL
                .into_iter()
                .map(|locale| (locale.native_name().to_owned(), Some(locale))),
        )
        .map(|(label, locale)| {
            Row::new(
                format!("{} {title}: {label}", marker(ui.locale_choice == locale)),
                "",
                Action::command(Command::SetLocale { locale }),
            )
        })
        .collect()
}

fn waveform_rows(snap: &AppSnapshot) -> Vec<Row> {
    let l = snap.ui.locale();
    let title = l.t("settings.waveform");
    [true, false]
        .into_iter()
        .map(|enabled| {
            let state = if enabled {
                l.t("settings.waveform_on")
            } else {
                l.t("settings.waveform_off")
            };
            Row::new(
                format!("{} {title}: {state}", marker(snap.ui.waveform == enabled)),
                "",
                Action::command(Command::SetWaveform { enabled }),
            )
        })
        .collect()
}

fn cache_rows(snap: &AppSnapshot) -> Vec<Row> {
    let l = snap.ui.locale();
    let cache = snap.cache;
    let usage = l
        .t("settings.cache_usage")
        .arg("used", fmt::megabytes(cache.used_bytes))
        .arg("max", fmt::megabytes(cache.max_bytes));
    let mut rows = vec![Row::new(
        format!("{}: {usage}", l.t("settings.cache")),
        l.t("settings.cache_clear_hint"),
        Action::command(Command::ClearCache),
    )];
    let limit = l.t("settings.cache_limit");
    rows.extend(CACHE_LIMIT_CHOICES_MB.map(|max_size_mb| {
        Row::new(
            format!(
                "{} {limit}: {max_size_mb} MB",
                marker(cache.max_bytes == max_size_mb * 1024 * 1024)
            ),
            "",
            Action::command(Command::SetCacheLimit { max_size_mb }),
        )
    }));
    rows
}

fn version_rows(snap: &AppSnapshot) -> Vec<Row> {
    let l = snap.ui.locale();
    let server = match &snap.auth {
        AuthState::SignedIn { server_info, .. } => {
            format!("claveso-server {}", server_info.version)
        }
        _ => l.t("settings.signed_out").to_string(),
    };
    vec![
        Row::new(
            format!(
                "{}: claveso-tui {}",
                l.t("settings.client"),
                env!("CARGO_PKG_VERSION")
            ),
            "",
            Action::None,
        ),
        Row::new(
            format!("{}: {server}", l.t("settings.server")),
            "",
            Action::None,
        ),
    ]
}

fn preamp_rows(l: Locale, preamp_db: f64) -> Vec<Row> {
    let current = l
        .t("settings.preamp_current")
        .arg("value", format!("{preamp_db:+.1} dB"));
    [-1.0_f64, 1.0]
        .into_iter()
        .map(|delta| {
            Row::new(
                format!("{} {delta:+} dB", l.t("settings.preamp")),
                current.clone(),
                Action::command(Command::AdjustPreamp { delta_db: delta }),
            )
        })
        .collect()
}
