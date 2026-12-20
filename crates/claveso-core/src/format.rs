//! Display text helpers shared by every frontend so labels never drift between clients.

use claveso_sdk::protocol::{
    ArtistRef, Credit, EnabledConnector, HistoryEntry, HistoryKind, MemberRole, Role, SyncedLine,
    Track, TranscodeProfile,
};

use crate::config::{AudioQuality, ReplayGainMode};
use crate::i18n::Locale;
use crate::ports::{OutputDevice, OutputKind};

use crate::snapshot::ConnectStatus;

/// Names the known connectors behind a related section, or the generic attribution.
#[must_use]
pub fn related_sources(
    locale: Locale,
    sources: &[String],
    connectors: &[EnabledConnector],
) -> Option<String> {
    if sources.is_empty() {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for source in sources {
        if let Some(connector) = connectors.iter().find(|connector| connector.id == *source)
            && !names.contains(&connector.name.as_str())
        {
            names.push(&connector.name);
        }
    }
    if names.is_empty() {
        Some(locale.t("common.related_generic_source").into())
    } else {
        Some(
            locale
                .t("common.related_sources")
                .arg("sources", names.join(", "))
                .into(),
        )
    }
}

/// Formats milliseconds as `mm:ss`.
#[must_use]
pub fn duration_ms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    format!("{:02}:{:02}", total_secs / 60, total_secs % 60)
}

/// Formats a signed server duration as `mm:ss`, treating negatives as zero.
#[must_use]
pub fn duration_i64(ms: i64) -> String {
    duration_ms(ms.max(0).cast_unsigned())
}

/// Returns the track duration in milliseconds, treating negatives as zero.
#[must_use]
pub const fn track_duration_ms(track: &Track) -> u64 {
    if track.duration_ms < 0 {
        0
    } else {
        track.duration_ms.cast_unsigned()
    }
}

/// Formats a byte count in MiB with one decimal, such as `12.5 MB`.
#[must_use]
pub fn megabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / (1 << 20);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// Labels an output device kind.
#[must_use]
pub fn output_kind(locale: Locale, kind: OutputKind) -> String {
    let label = match kind {
        OutputKind::Speakers => locale.t("format.output.speakers"),
        OutputKind::Headphones => locale.t("format.output.headphones"),
        OutputKind::Bluetooth => locale.t("format.output.bluetooth"),
        OutputKind::Display => locale.t("format.output.display"),
        OutputKind::Usb => locale.t("format.output.usb"),
        OutputKind::Network => locale.t("format.output.network"),
        OutputKind::Virtual => locale.t("format.output.virtual"),
        OutputKind::Other => locale.t("format.output.other"),
    };
    label.into()
}

/// Names the device this client plays to: the chosen id's device, else the OS default.
#[must_use]
pub fn current_output(locale: Locale, chosen: Option<&str>, devices: &[OutputDevice]) -> String {
    match chosen {
        Some(id) => devices
            .iter()
            .find(|device| device.id == id)
            .map_or(id, |device| device.name.as_str())
            .to_owned(),
        None => devices.iter().find(|device| device.is_default).map_or_else(
            || locale.t("format.output.system_default").into(),
            |device| device.name.clone(),
        ),
    }
}

/// Describes an output device row: its kind, plus its id when another device shares its name.
#[must_use]
pub fn output_detail(locale: Locale, device: &OutputDevice, devices: &[OutputDevice]) -> String {
    let kind = output_kind(locale, device.kind);
    let shared = devices
        .iter()
        .any(|other| other.id != device.id && other.name == device.name);
    if shared {
        format!("{kind} · {}", device.id)
    } else {
        kind
    }
}

/// Joins artist names, or a translated `Unknown Artist` when empty.
#[must_use]
pub fn artists(locale: Locale, artists: &[ArtistRef]) -> String {
    if artists.is_empty() {
        return locale.t("format.unknown_artist").into();
    }
    artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Names a credit role.
#[must_use]
pub fn role(locale: Locale, role: Role) -> String {
    let label = match role {
        Role::Artist => locale.t("format.role.artist"),
        Role::AlbumArtist => locale.t("format.role.album_artist"),
        Role::Composer => locale.t("format.role.composer"),
        Role::Lyricist => locale.t("format.role.lyricist"),
        Role::Conductor => locale.t("format.role.conductor"),
        Role::Arranger => locale.t("format.role.arranger"),
        Role::Producer => locale.t("format.role.producer"),
        Role::Engineer => locale.t("format.role.engineer"),
        Role::Mixer => locale.t("format.role.mixer"),
        Role::DjMixer => locale.t("format.role.dj_mixer"),
        Role::Remixer => locale.t("format.role.remixer"),
        Role::Director => locale.t("format.role.director"),
        Role::Performer => locale.t("format.role.performer"),
    };
    label.into()
}

/// Labels a Jam member role.
#[must_use]
pub fn member_role(locale: Locale, role: MemberRole) -> String {
    let label = match role {
        MemberRole::Owner => locale.t("format.member_role.owner"),
        MemberRole::Controller => locale.t("format.member_role.controller"),
        MemberRole::Contributor => locale.t("format.member_role.contributor"),
    };
    label.into()
}

/// Formats a credit role with its instrument, e.g. `Producer (Lead Guitar)`.
#[must_use]
pub fn credit_role(locale: Locale, credit: &Credit) -> String {
    let role = role(locale, credit.role);
    match credit.instrument.as_deref() {
        Some(inst) => format!("{role} ({inst})"),
        None => role,
    }
}

/// Formats codec, sample rate, and bit depth or bitrate, e.g. `FLAC · 88.2 kHz · 24-bit`.
#[must_use]
pub fn audio_spec(track: &Track) -> String {
    let mut parts = vec![track.format.to_ascii_uppercase()];
    if let Some(hz) = track.sample_rate_hz {
        parts.push(format!("{}.{} kHz", hz / 1_000, (hz % 1_000) / 100));
    }
    if let Some(bits) = track.bit_depth {
        parts.push(format!("{bits}-bit"));
    } else if let Some(kbps) = track.bitrate_kbps {
        parts.push(format!("{kbps} kbps"));
    }
    parts.join(" · ")
}

/// Formats the disc and track numbers with their totals, e.g. `Disc 2/2 · Track 3/12`.
#[must_use]
pub fn track_position(locale: Locale, track: &Track) -> Option<String> {
    let mut parts = Vec::new();
    if let (Some(number), Some(total)) = (track.disc_number, track.disc_total)
        && total > 1
    {
        let mut disc = locale
            .t("format.disc_of")
            .arg("number", number)
            .arg("total", total)
            .to_string();
        if let Some(subtitle) = &track.disc_subtitle {
            disc.push_str(" · ");
            disc.push_str(subtitle);
        }
        parts.push(disc);
    }
    if let (Some(number), Some(total)) = (track.track_number, track.track_total) {
        parts.push(
            locale
                .t("format.track_of")
                .arg("number", number)
                .arg("total", total)
                .to_string(),
        );
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

/// Formats the track `ReplayGain` tags, or a translated `None` when untagged.
#[must_use]
pub fn replay_gain(locale: Locale, track: &Track) -> String {
    track.replay_gain.as_ref().map_or_else(
        || locale.t("format.replay_gain.none").into(),
        |rg| {
            let gain = format!("{:+.2} dB", rg.track_gain_db);
            match rg.track_peak {
                Some(peak) => locale
                    .t("format.replay_gain.peak")
                    .arg("gain", gain)
                    .arg("peak", format!("{peak:.3}"))
                    .into(),
                None => locale
                    .t("format.replay_gain.unknown_peak")
                    .arg("gain", gain)
                    .into(),
            }
        },
    )
}

/// Formats a transcode profile choice, e.g. `OPUS 128 kbps`.
#[must_use]
pub fn transcode_profile(profile: &TranscodeProfile) -> String {
    format!(
        "{} {} kbps",
        profile.codec.to_ascii_uppercase(),
        profile.bitrate_kbps
    )
}

/// Builds the server account page URL from a profile base URL.
#[must_use]
pub fn account_url(base_url: &str) -> Option<String> {
    let base = base_url.trim_end_matches('/');
    (!base.is_empty()).then(|| format!("{base}/account"))
}

/// Formats the selected stream quality, e.g. `Original` or `OPUS-128`.
#[must_use]
pub fn audio_quality(locale: Locale, quality: &AudioQuality) -> String {
    match quality {
        AudioQuality::Original => locale.t("format.original").into(),
        AudioQuality::Auto => locale.t("format.auto").into(),
        AudioQuality::Transcode { profile } => profile.to_ascii_uppercase(),
    }
}

/// Returns the `ReplayGain` mode label.
#[must_use]
pub fn replay_gain_mode(locale: Locale, mode: ReplayGainMode) -> String {
    let label = match mode {
        ReplayGainMode::Off => locale.t("format.replay_gain.off"),
        ReplayGainMode::Track => locale.t("format.replay_gain.track"),
        ReplayGainMode::Album => locale.t("format.replay_gain.album"),
    };
    label.into()
}

/// Formats a history entry outcome, e.g. `Played · 03:20`.
#[must_use]
pub fn history_outcome(locale: Locale, entry: &HistoryEntry) -> String {
    let kind = match entry.kind {
        HistoryKind::Play => locale.t("format.played"),
        HistoryKind::Skip => locale.t("format.skipped"),
    };
    format!("{kind} · {}", duration_ms(entry.listened_ms))
}

const BIO_PREVIEW_CHARS: usize = 280;

/// Returns the full artist biography or a placeholder.
#[must_use]
pub fn bio(locale: Locale, bio: Option<&str>) -> String {
    bio.map_or_else(|| locale.t("format.no_bio").into(), str::to_owned)
}

/// Returns the first paragraph of the biography, cut at a word boundary.
#[must_use]
pub fn bio_preview(locale: Locale, bio: Option<&str>) -> String {
    let Some(first) = bio.and_then(|b| b.split("\n\n").next()) else {
        return locale.t("format.no_bio").into();
    };
    if first.chars().count() <= BIO_PREVIEW_CHARS {
        return first.to_owned();
    }
    let cut: String = first.chars().take(BIO_PREVIEW_CHARS).collect();
    let end = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", &cut[..end])
}

/// Returns the user-facing Connect status label.
#[must_use]
pub fn connect_status(locale: Locale, status: ConnectStatus) -> String {
    let label = match status {
        ConnectStatus::Connected => locale.t("format.connect.connected"),
        ConnectStatus::Connecting => locale.t("format.connect.connecting"),
        ConnectStatus::Reconnecting => locale.t("format.connect.reconnecting"),
        ConnectStatus::Disconnected => locale.t("format.connect.disconnected"),
        ConnectStatus::Closed => locale.t("format.connect.closed"),
    };
    label.into()
}

/// Returns up to two uppercase initials, or `CL` when `name` has none.
#[must_use]
pub fn initials(name: &str) -> String {
    let out: String = name
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().find(|ch| ch.is_alphanumeric()))
        .flat_map(char::to_uppercase)
        .collect();
    if out.is_empty() { "CL".to_owned() } else { out }
}

/// Returns the synced lyric line active at `position_ms`.
#[must_use]
pub fn active_lyric_index(lines: &[SyncedLine], position_ms: u64) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    Some(
        lines
            .partition_point(|line| line.start_ms <= position_ms)
            .saturating_sub(1),
    )
}

#[cfg(test)]
mod tests {
    use claveso_sdk::protocol::SyncedLine;

    use super::*;
    use crate::testing::{album, artist_ref, track};

    fn output(id: &str, name: &str, is_default: bool) -> OutputDevice {
        OutputDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: OutputKind::Speakers,
            is_default,
        }
    }

    #[test]
    fn track_position_marks_multi_disc_and_totals() {
        let by = artist_ref(2, "Daft Punk");
        let album = album(3, "Random Access Memories", &by);
        let mut track = track(4, "Get Lucky", &album);
        assert_eq!(track_position(Locale::En, &track), None);

        track.track_total = Some(12);
        assert_eq!(
            track_position(Locale::En, &track).as_deref(),
            Some("Track 1/12")
        );

        track.disc_total = Some(1);
        assert_eq!(
            track_position(Locale::En, &track).as_deref(),
            Some("Track 1/12")
        );

        track.disc_total = Some(2);
        track.disc_subtitle = Some("Live".to_owned());
        assert_eq!(
            track_position(Locale::En, &track).as_deref(),
            Some("Disc 1/2 · Live · Track 1/12")
        );
        assert_eq!(
            track_position(Locale::PtBr, &track).as_deref(),
            Some("Disco 1/2 · Live · Faixa 1/12")
        );
    }

    #[test]
    fn related_sources_names_known_connectors_and_generic_otherwise() {
        let connectors = [EnabledConnector {
            id: "lastfm".to_owned(),
            name: "Last.fm".to_owned(),
            capabilities: vec![
                claveso_sdk::protocol::ConnectorCapability::ArtistArtwork,
                claveso_sdk::protocol::ConnectorCapability::Similarity,
            ],
        }];
        assert_eq!(
            related_sources(Locale::En, &["lastfm".to_owned()], &connectors).as_deref(),
            Some("Suggested by Last.fm")
        );
        assert_eq!(
            related_sources(Locale::En, &["unknown".to_owned()], &connectors).as_deref(),
            Some("Suggested by connected services")
        );
        assert_eq!(
            related_sources(Locale::PtBr, &["unknown".to_owned()], &connectors).as_deref(),
            Some("Sugerido por serviços conectados")
        );
        assert_eq!(related_sources(Locale::En, &[], &connectors), None);
    }

    #[test]
    fn account_url_trims_trailing_slash_and_rejects_empty_base() {
        assert_eq!(
            account_url("https://music.example.com/"),
            Some("https://music.example.com/account".to_owned())
        );
        assert_eq!(
            account_url("http://127.0.0.1:3000"),
            Some("http://127.0.0.1:3000/account".to_owned())
        );
        assert_eq!(account_url(""), None);
        assert_eq!(account_url("/"), None);
    }

    #[test]
    fn current_output_names_the_chosen_id_then_the_os_default() {
        let devices = [
            output("usb-1", "USB DAC", false),
            output("builtin", "Speakers", true),
        ];
        assert_eq!(
            current_output(Locale::En, Some("usb-1"), &devices),
            "USB DAC"
        );
        assert_eq!(current_output(Locale::En, Some("gone"), &devices), "gone");
        assert_eq!(current_output(Locale::En, None, &devices), "Speakers");
        assert_eq!(current_output(Locale::En, None, &[]), "System default");
        assert_eq!(current_output(Locale::PtBr, None, &[]), "Padrão do sistema");
    }

    #[test]
    fn output_detail_adds_the_id_only_for_repeated_names() {
        let devices = [
            output("alsa:front:CARD=PCH", "Intel PCH Analog", false),
            output("alsa:sysdefault:CARD=PCH", "Intel PCH Analog", true),
            output("usb-1", "USB DAC", false),
        ];
        assert_eq!(
            output_detail(Locale::En, &devices[0], &devices),
            "Speakers · alsa:front:CARD=PCH"
        );
        assert_eq!(output_detail(Locale::En, &devices[2], &devices), "Speakers");
    }

    #[test]
    fn megabytes_rounds_down_to_a_tenth() {
        assert_eq!(megabytes(0), "0.0 MB");
        assert_eq!(megabytes(200 * 1024 * 1024), "200.0 MB");
        assert_eq!(megabytes(1024 * 1024 + 1024 * 1024 / 2), "1.5 MB");
    }

    fn line(start_ms: u64) -> SyncedLine {
        SyncedLine {
            start_ms,
            text: String::new(),
        }
    }

    #[test]
    fn active_lyric_index_tracks_position() {
        let lines = [line(1_000), line(5_000), line(10_000)];
        assert_eq!(active_lyric_index(&[], 10), None);
        assert_eq!(active_lyric_index(&lines, 0), Some(0));
        assert_eq!(active_lyric_index(&lines, 4_999), Some(0));
        assert_eq!(active_lyric_index(&lines, 5_000), Some(1));
        assert_eq!(active_lyric_index(&lines, 12_000), Some(2));
    }

    #[test]
    fn formats_durations_initials_and_fallbacks() {
        assert_eq!(duration_ms(0), "00:00");
        assert_eq!(duration_ms(337_000), "05:37");
        assert_eq!(duration_i64(-5), "00:00");
        assert_eq!(initials("daft punk forever"), "DP");
        assert_eq!(initials("   "), "CL");
        assert_eq!(initials("...o amor"), "OA");
        assert_eq!(initials("élan vital"), "ÉV");
        assert_eq!(artists(Locale::En, &[]), "Unknown Artist");
        assert_eq!(artists(Locale::PtBr, &[]), "Artista desconhecido");
        assert_eq!(bio_preview(Locale::En, Some("First.\n\nSecond.")), "First.");
        let long = "word ".repeat(100);
        let preview = bio_preview(Locale::En, Some(&long));
        assert!(preview.ends_with('…') && preview.chars().count() <= 281);
    }
}
