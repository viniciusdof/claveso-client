//! Persisted user preferences stored in the shared `config.toml`.

mod file;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::config::{
    AudioQuality, ClientFlavor, CoreConfig, MAX_PREAMP_DB, MIN_PREAMP_DB, ReplayGainMode,
    SecretBackend,
};
use crate::i18n::Locale;
use crate::theme::ThemeVariant;

pub(crate) use self::file::SettingsStore;

/// Cover cache budgets, in MiB, that frontends offer as choices.
pub const CACHE_LIMIT_CHOICES_MB: [u64; 4] = [100, 200, 500, 1_000];
const MIB: usize = 1 << 20;
const BUFFER_MS_RANGE: std::ops::RangeInclusive<u32> = 50..=5_000;
const READAHEAD_MB_RANGE: std::ops::RangeInclusive<u32> = 1..=64;
const SEEK_STEP_SECS_RANGE: std::ops::RangeInclusive<u32> = 1..=300;
const VOLUME_STEP_RANGE: std::ops::RangeInclusive<i8> = 1..=50;
const CACHE_MAX_SIZE_MB_RANGE: std::ops::RangeInclusive<u64> = 1..=1_048_576;
const LOG_MAX_DAYS_RANGE: std::ops::RangeInclusive<u16> = 1..=365;
const MAX_SETTINGS_BYTES: u64 = 64 * 1024;

/// User preferences shared by every client on this machine.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserSettings {
    audio: AudioSettings,
    playback: PlaybackSettings,
    ui: UiSettings,
    cache: CacheSettings,
    logging: LoggingSettings,
    secrets: SecretsSettings,
    devices: DeviceNames,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SecretsSettings {
    backend: SecretBackend,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AudioSettings {
    quality: QualitySetting,
    transcode_profile: Option<String>,
    replay_gain: ReplayGainMode,
    preamp_db: f64,
    output_device: Option<String>,
    buffer_ms: u32,
    readahead_mb: u32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            quality: QualitySetting::default(),
            transcode_profile: None,
            replay_gain: ReplayGainMode::default(),
            preamp_db: 0.0,
            output_device: None,
            buffer_ms: 500,
            readahead_mb: 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlaybackSettings {
    seek_step_secs: u32,
    volume_step: i8,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            seek_step_secs: 10,
            volume_step: 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CacheSettings {
    max_size_mb: u64,
}

impl Default for CacheSettings {
    fn default() -> Self {
        Self { max_size_mb: 200 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum QualitySetting {
    #[default]
    Original,
    Auto,
    Transcode,
}

impl AudioSettings {
    fn quality(&self) -> Result<AudioQuality, CoreError> {
        match self.quality {
            QualitySetting::Original => Ok(AudioQuality::Original),
            QualitySetting::Auto => Ok(AudioQuality::Auto),
            QualitySetting::Transcode => {
                let profile = self
                    .transcode_profile
                    .as_deref()
                    .map(str::trim)
                    .filter(|profile| !profile.is_empty())
                    .ok_or_else(|| {
                        CoreError::InvalidConfig(
                            "audio.transcode_profile is required when quality = \"transcode\""
                                .to_owned(),
                        )
                    })?;
                Ok(AudioQuality::Transcode {
                    profile: profile.to_owned(),
                })
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct UiSettings {
    theme: ThemeVariant,
    locale: Option<Locale>,
    waveform: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: ThemeVariant::default(),
            locale: None,
            waveform: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LoggingSettings {
    filter: Option<String>,
    max_days: u16,
}

impl Default for LoggingSettings {
    fn default() -> Self {
        Self {
            filter: None,
            max_days: 7,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DeviceNames {
    tui: Option<String>,
    desktop: Option<String>,
}

impl UserSettings {
    /// Returns the persisted theme variant.
    #[must_use]
    pub fn theme(&self) -> ThemeVariant {
        self.ui.theme
    }

    /// Returns the chosen interface language; `None` follows the OS.
    #[must_use]
    pub fn locale(&self) -> Option<Locale> {
        self.ui.locale
    }

    /// Returns whether the seek bar draws the analyzed waveform.
    #[must_use]
    pub fn waveform(&self) -> bool {
        self.ui.waveform
    }

    /// Returns the configured log filter directives.
    #[must_use]
    pub fn log_filter(&self) -> Option<&str> {
        self.logging.filter.as_deref()
    }

    /// Returns how many daily log files to keep.
    #[must_use]
    pub fn log_max_days(&self) -> u16 {
        self.logging.max_days
    }

    /// Returns the configured token storage backend.
    #[must_use]
    pub fn secret_backend(&self) -> SecretBackend {
        self.secrets.backend
    }

    /// Returns the configured audio output device id; `None` follows the OS default device.
    #[must_use]
    pub fn output_device(&self) -> Option<&str> {
        self.audio.output_device.as_deref()
    }

    /// Returns the audio output buffer length in milliseconds.
    #[must_use]
    pub fn buffer_ms(&self) -> u32 {
        self.audio.buffer_ms
    }

    /// Returns how many bytes of a stream to download ahead of the playback position.
    #[must_use]
    pub fn readahead_bytes(&self) -> usize {
        usize::try_from(self.audio.readahead_mb).map_or(usize::MAX, |mb| mb.saturating_mul(MIB))
    }

    pub(crate) fn seek_step_ms(&self) -> u32 {
        self.playback.seek_step_secs.saturating_mul(1_000)
    }

    pub(crate) fn volume_step(&self) -> i8 {
        self.playback.volume_step
    }

    pub(crate) fn cache_max_bytes(&self) -> u64 {
        self.cache.max_size_mb.saturating_mul(1 << 20)
    }

    /// Returns the device name configured for `flavor`.
    #[must_use]
    pub fn device_name(&self, flavor: ClientFlavor) -> Option<&str> {
        match flavor {
            ClientFlavor::Tui => self.devices.tui.as_deref(),
            ClientFlavor::Desktop => self.devices.desktop.as_deref(),
            ClientFlavor::Mobile | ClientFlavor::Tv => None,
        }
    }

    pub(crate) fn audio_quality(&self) -> Result<AudioQuality, CoreError> {
        self.audio.quality()
    }

    pub(crate) fn replay_gain(&self) -> (ReplayGainMode, f64) {
        (self.audio.replay_gain, self.audio.preamp_db)
    }

    pub(crate) fn from_config(config: &CoreConfig) -> Self {
        let (quality, transcode_profile) = match &config.audio_quality {
            AudioQuality::Original => (QualitySetting::Original, None),
            AudioQuality::Auto => (QualitySetting::Auto, None),
            AudioQuality::Transcode { profile } => {
                (QualitySetting::Transcode, Some(profile.clone()))
            }
        };
        Self {
            audio: AudioSettings {
                quality,
                transcode_profile,
                replay_gain: config.replay_gain_mode,
                preamp_db: config.preamp_db,
                ..AudioSettings::default()
            },
            ..Self::default()
        }
    }

    pub(crate) fn set_quality(&mut self, quality: &AudioQuality) {
        match quality {
            AudioQuality::Original => self.audio.quality = QualitySetting::Original,
            AudioQuality::Auto => {
                self.audio.quality = QualitySetting::Auto;
                self.audio.transcode_profile = None;
            }
            AudioQuality::Transcode { profile } => {
                self.audio.quality = QualitySetting::Transcode;
                self.audio.transcode_profile = Some(profile.clone());
            }
        }
    }

    pub(crate) fn set_replay_gain(&mut self, mode: ReplayGainMode, preamp_db: f64) {
        self.audio.replay_gain = mode;
        self.audio.preamp_db = preamp_db;
    }

    pub(crate) fn set_theme(&mut self, theme: ThemeVariant) {
        self.ui.theme = theme;
    }

    pub(crate) fn set_locale(&mut self, locale: Option<Locale>) {
        self.ui.locale = locale;
    }

    pub(crate) fn set_waveform(&mut self, enabled: bool) {
        self.ui.waveform = enabled;
    }

    pub(crate) fn set_output_device(&mut self, device: Option<String>) {
        self.audio.output_device = device;
    }

    pub(crate) fn set_cache_max_size_mb(&mut self, max_size_mb: u64) {
        self.cache.max_size_mb = max_size_mb;
    }

    fn validate(&self) -> Result<(), CoreError> {
        self.audio.quality()?;
        if !self.audio.preamp_db.is_finite()
            || !(MIN_PREAMP_DB..=MAX_PREAMP_DB).contains(&self.audio.preamp_db)
        {
            return Err(CoreError::InvalidConfig(
                "audio.preamp_db must be finite and within -12..=12 dB".to_owned(),
            ));
        }
        let blank = |name: Option<&str>| name.is_some_and(|name| name.trim().is_empty());
        if blank(self.devices.tui.as_deref()) || blank(self.devices.desktop.as_deref()) {
            return Err(CoreError::InvalidConfig(
                "device names must not be empty".to_owned(),
            ));
        }
        if blank(self.audio.output_device.as_deref()) {
            return Err(CoreError::InvalidConfig(
                "audio.output_device must not be empty; remove it to use the OS default".to_owned(),
            ));
        }
        check_range("audio.buffer_ms", self.audio.buffer_ms, &BUFFER_MS_RANGE)?;
        check_range(
            "audio.readahead_mb",
            self.audio.readahead_mb,
            &READAHEAD_MB_RANGE,
        )?;
        check_range(
            "playback.seek_step_secs",
            self.playback.seek_step_secs,
            &SEEK_STEP_SECS_RANGE,
        )?;
        check_range(
            "playback.volume_step",
            self.playback.volume_step,
            &VOLUME_STEP_RANGE,
        )?;
        check_range(
            "cache.max_size_mb",
            self.cache.max_size_mb,
            &CACHE_MAX_SIZE_MB_RANGE,
        )?;
        check_range(
            "logging.max_days",
            self.logging.max_days,
            &LOG_MAX_DAYS_RANGE,
        )
    }
}

fn check_range<T: Copy + PartialOrd + std::fmt::Display>(
    key: &str,
    value: T,
    range: &std::ops::RangeInclusive<T>,
) -> Result<(), CoreError> {
    if range.contains(&value) {
        return Ok(());
    }
    Err(CoreError::InvalidConfig(format!(
        "{key} must be within {}..={}, got {value}",
        range.start(),
        range.end()
    )))
}
