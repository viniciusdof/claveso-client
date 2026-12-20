use claveso_core::{AudioQuality, AuthState, CACHE_LIMIT_CHOICES_MB, Command, ReplayGainMode};
use rune::{El, IntoTextStr, col, el, icon, row, text};

use crate::icons;
use crate::state::AppState;
use crate::theme::{
    MONO_MD, Palette, RADIUS, TYPE_BODY, TYPE_BODY_BOLD, TYPE_CAPTION, TYPE_SECTION, Theme,
    ThemeVariant, size, space,
};
use crate::widgets::{chip, divider, page_title};
use claveso_core::format as fmt;
use claveso_core::i18n::Locale;

pub(crate) fn view(state: &AppState) -> El {
    let p = state.palette();
    let l = state.snapshot.ui.locale();
    col()
        .key("settings-view")
        .w_full()
        .max_w(size::CONTENT_MAX_W)
        .gap(space::XXL)
        .child(
            col()
                .gap(space::XS)
                .child(page_title(l.t("settings.title").to_string(), p))
                .child(
                    text(l.t("settings.subtitle").to_string())
                        .font(TYPE_CAPTION)
                        .color(p.soft),
                ),
        )
        .child(audio_card(state))
        .child(appearance_card(state))
        .child(storage_card(state))
        .child(connect_card(state))
}

fn card(key: &'static str, title: impl IntoTextStr, p: Palette) -> El {
    col()
        .key(key)
        .w_full()
        .padding(space::XL)
        .gap(space::XL)
        .radius(RADIUS)
        .fill(p.well)
        .border(size::HAIRLINE, p.line)
        .child(text(title).font(TYPE_SECTION).color(p.fg))
}

fn setting_group(title: impl IntoTextStr, hint: Option<String>, control: El, p: Palette) -> El {
    let group = col()
        .gap(space::SM)
        .child(text(title).font(TYPE_BODY_BOLD).color(p.fg));
    let group = match hint {
        Some(hint) => group.child(text(hint).font(TYPE_CAPTION).color(p.faint)),
        None => group,
    };
    group.child(control)
}

fn audio_card(state: &AppState) -> El {
    let p = state.palette();
    let l = state.snapshot.ui.locale();
    let playback = &state.snapshot.playback;
    let mut qualities = vec![(l.t("settings.original").to_string(), AudioQuality::Original)];
    if let AuthState::SignedIn { server_info, .. } = &state.snapshot.auth {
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
    let quality_row = qualities.into_iter().fold(
        row().key("settings-quality").gap(space::MD),
        |acc, (label, quality)| {
            let active = playback.audio_quality == quality;
            acc.child(chip(
                format!("quality-{label}"),
                label,
                active,
                p,
                move |s: &mut AppState| {
                    s.dispatch(Command::SetAudioQuality {
                        quality: quality.clone(),
                    });
                },
            ))
        },
    );

    let preamp_db = playback.preamp_db;
    let rg_row = [
        ("off", ReplayGainMode::Off),
        ("track", ReplayGainMode::Track),
        ("album", ReplayGainMode::Album),
    ]
    .into_iter()
    .fold(
        row().key("settings-rg").gap(space::MD),
        |acc, (id, mode)| {
            acc.child(chip(
                format!("rg-{id}"),
                fmt::replay_gain_mode(l, mode),
                playback.replay_gain_mode == mode,
                p,
                move |s: &mut AppState| s.dispatch(Command::SetReplayGain { mode, preamp_db }),
            ))
        },
    );

    card("settings-audio-card", l.t("settings.audio").to_string(), p)
        .child(setting_group(
            l.t("settings.stream_quality").to_string(),
            None,
            quality_row,
            p,
        ))
        .child(divider(p))
        .child(setting_group(
            "ReplayGain 2.0",
            Some(l.t("settings.replay_gain_hint").to_string()),
            rg_row,
            p,
        ))
        .child(divider(p))
        .child(setting_group(
            l.t("settings.preamp").to_string(),
            Some(l.t("settings.preamp_hint").to_string()),
            preamp_row(playback.preamp_db, p),
            p,
        ))
}

fn storage_card(state: &AppState) -> El {
    let p = state.palette();
    let l = state.snapshot.ui.locale();
    let cache = state.snapshot.cache;
    let usage = row()
        .key("settings-cache-usage")
        .w_full()
        .gap(space::LG)
        .justify_between()
        .center_y()
        .child(
            text(
                l.t("settings.cache_usage")
                    .arg("used", fmt::megabytes(cache.used_bytes))
                    .arg("max", fmt::megabytes(cache.max_bytes))
                    .to_string(),
            )
            .font(MONO_MD)
            .color(p.fg),
        )
        .child(chip(
            "settings-clear-cache",
            l.t("settings.cache_clear"),
            false,
            p,
            |s: &mut AppState| s.dispatch(Command::ClearCache),
        ));
    let limits = CACHE_LIMIT_CHOICES_MB.into_iter().fold(
        row().key("settings-cache-limit").gap(space::MD),
        |acc, max_size_mb| {
            acc.child(chip(
                format!("cache-limit-{max_size_mb}"),
                format!("{max_size_mb} MB"),
                cache.max_bytes == max_size_mb * 1024 * 1024,
                p,
                move |s: &mut AppState| s.dispatch(Command::SetCacheLimit { max_size_mb }),
            ))
        },
    );
    card(
        "settings-storage-card",
        l.t("settings.storage").to_string(),
        p,
    )
    .child(setting_group(
        l.t("settings.cache").to_string(),
        Some(l.t("settings.cache_hint").to_string()),
        usage,
        p,
    ))
    .child(divider(p))
    .child(setting_group(
        l.t("settings.cache_limit").to_string(),
        Some(l.t("settings.cache_limit_hint").to_string()),
        limits,
        p,
    ))
}

fn preamp_row(preamp_db: f64, p: Palette) -> El {
    let step = |delta: f64| {
        chip(
            if delta < 0.0 {
                "preamp-down"
            } else {
                "preamp-up"
            },
            if delta < 0.0 { "-1 dB" } else { "+1 dB" },
            false,
            p,
            move |s: &mut AppState| {
                s.dispatch(Command::AdjustPreamp { delta_db: delta });
            },
        )
    };
    row()
        .key("settings-preamp")
        .gap(space::MD)
        .center_y()
        .child(
            text(format!("{preamp_db:+.1} dB"))
                .font(MONO_MD)
                .color(p.fg),
        )
        .child(step(-1.0))
        .child(step(1.0))
}

fn appearance_card(state: &AppState) -> El {
    let p = state.palette();
    let l = state.snapshot.ui.locale();
    card(
        "settings-appearance-card",
        l.t("settings.appearance").to_string(),
        p,
    )
    .child(
        [ThemeVariant::Dark, ThemeVariant::Light]
            .into_iter()
            .fold(row().w_full().gap(space::LG), |acc, variant| {
                acc.child(theme_card(variant, state.theme.variant == variant, p))
            }),
    )
    .child(divider(p))
    .child(language_group(state))
    .child(divider(p))
    .child(waveform_group(state))
}

fn waveform_group(state: &AppState) -> El {
    let p = state.palette();
    let ui = state.snapshot.ui;
    let l = ui.locale();
    let chips = [
        (true, "on", l.t("settings.waveform_on")),
        (false, "off", l.t("settings.waveform_off")),
    ]
    .into_iter()
    .fold(
        row().key("settings-waveform").gap(space::MD),
        |acc, (enabled, id, label)| {
            acc.child(chip(
                format!("waveform-{id}"),
                label,
                ui.waveform == enabled,
                p,
                move |s: &mut AppState| s.dispatch(Command::SetWaveform { enabled }),
            ))
        },
    );
    setting_group(l.t("settings.waveform").to_string(), None, chips, p)
}

fn language_group(state: &AppState) -> El {
    let p = state.palette();
    let ui = state.snapshot.ui;
    let locale = ui.locale();
    let system = locale
        .t("settings.language_system")
        .arg("language", ui.system_locale.native_name());
    let choices = std::iter::once((system.to_string(), None)).chain(
        Locale::ALL
            .into_iter()
            .map(|locale| (locale.native_name().to_owned(), Some(locale))),
    );
    let chips = choices.fold(
        row().key("settings-language").gap(space::MD),
        |acc, (label, locale)| {
            acc.child(chip(
                format!("language-{}", locale.map_or("system", Locale::id)),
                label,
                ui.locale_choice == locale,
                p,
                move |s: &mut AppState| s.dispatch(Command::SetLocale { locale }),
            ))
        },
    );
    setting_group(locale.t("settings.language").to_string(), None, chips, p)
}

fn theme_card(variant: ThemeVariant, active: bool, p: Palette) -> El {
    let name = variant.label();
    let preview = Theme::new(variant).palette;
    let dot = |color| el().size(space::MD, space::MD).radius(RADIUS).fill(color);
    row()
        .key(format!("settings-theme-{name}"))
        .role("button")
        .label(name)
        .grow(1.0)
        .min_w(0.0)
        .padding(space::LG)
        .gap(space::LG)
        .radius(RADIUS)
        .center_y()
        .justify_between()
        .fill(if active { p.well } else { p.panel })
        .border(size::HAIRLINE, if active { p.accent } else { p.line })
        .on_press(move |s: &mut AppState| s.select_theme(variant))
        .child(
            row()
                .gap(space::MD)
                .center_y()
                .child(
                    row()
                        .size(space::X4, space::X3)
                        .radius(RADIUS)
                        .fill(preview.bg)
                        .border(size::HAIRLINE, preview.line)
                        .center()
                        .gap(space::XS)
                        .child(dot(preview.accent))
                        .child(dot(preview.fg)),
                )
                .child(
                    text(name)
                        .font(MONO_MD)
                        .color(if active { p.fg } else { p.soft }),
                ),
        )
        .child(if active {
            icon(&icons::CHECK, size::ICON_SM).color(p.accent)
        } else {
            el().size(size::ICON_SM, size::ICON_SM)
        })
}

fn connect_card(state: &AppState) -> El {
    let p = state.palette();
    let l = state.snapshot.ui.locale();
    let connect = &state.snapshot.connect;
    let no_device = l.t("settings.no_device").to_string();
    let device_name = connect
        .devices
        .iter()
        .find(|d| Some(d.id) == connect.session.active_device)
        .map_or(no_device.as_str(), |d| d.name.as_str());
    let kv = |key: &str, value: String| {
        row()
            .w_full()
            .gap(space::LG)
            .justify_between()
            .center_y()
            .child(text(key).font(TYPE_BODY).color(p.soft))
            .child(text(value).font(MONO_MD).color(p.fg).truncate())
    };
    let server = match &state.snapshot.auth {
        AuthState::SignedIn { server_info, .. } => {
            format!("claveso-server {}", server_info.version)
        }
        _ => l.t("settings.signed_out").to_string(),
    };
    card("settings-connect-card", l.t("settings.sync").to_string(), p)
        .child(kv(
            &l.t("settings.connect_status").to_string(),
            fmt::connect_status(l, connect.status),
        ))
        .child(kv(
            &l.t("settings.active_device").to_string(),
            device_name.to_owned(),
        ))
        .child(
            kv(
                &l.t("settings.history_queue").to_string(),
                l.count(
                    "settings.pending_listens",
                    state.snapshot.pending_history_count,
                )
                .to_string(),
            )
            .child(chip(
                "settings-flush-history",
                l.t("settings.flush_now"),
                false,
                p,
                |s: &mut AppState| s.dispatch(Command::FlushHistory),
            )),
        )
        .child(
            kv(
                &l.t("settings.client").to_string(),
                format!("claveso-desktop {}", env!("CARGO_PKG_VERSION")),
            )
            .key("settings-client-version"),
        )
        .child(kv(&l.t("settings.server").to_string(), server).key("settings-server-version"))
}
