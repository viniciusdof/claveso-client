//! Configuration, server profile, and playback preference types.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::i18n::Locale;

const MAX_PROFILE_ID_LEN: usize = 64;

/// Stable identifier for a configured server profile.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ProfileId(String);

impl ProfileId {
    /// Creates a validated identifier containing only `[A-Za-z0-9_-]` (1..=64 bytes).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidConfig`] when `value` is empty, too long, or has unsafe chars.
    pub fn new(value: impl Into<String>) -> Result<Self, CoreError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > MAX_PROFILE_ID_LEN
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(CoreError::InvalidConfig(
                "profile id must be 1..=64 ASCII [A-Za-z0-9_-] characters".to_owned(),
            ));
        }
        Ok(Self(value))
    }

    /// Derives an identifier from a profile label, falling back to `base_url`, then `default`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidConfig`] only if the derived slug is somehow invalid.
    pub fn slugify(label: &str, base_url: &str) -> Result<Self, CoreError> {
        let source = if label.trim().is_empty() {
            base_url
        } else {
            label
        };
        let mut slug = String::new();
        for ch in source.chars() {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                slug.push(ch.to_ascii_lowercase());
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
            if slug.len() >= 32 {
                break;
            }
        }
        let trimmed = slug.trim_matches('-');
        Self::new(if trimmed.is_empty() {
            "default"
        } else {
            trimmed
        })
    }

    /// Returns the raw identifier string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ProfileId {
    type Error = CoreError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Client flavor used to isolate per-client device tokens on the same machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientFlavor {
    /// Terminal UI client (`claveso-tui`).
    Tui,
    /// Desktop GUI client (`claveso-desktop`).
    Desktop,
    /// Mobile client (e.g. iOS or Android).
    Mobile,
    /// TV client (e.g. Android TV).
    Tv,
}

impl ClientFlavor {
    /// Returns the canonical lowercase key segment for this flavor.
    #[must_use]
    pub const fn as_key(self) -> &'static str {
        match self {
            Self::Tui => "tui",
            Self::Desktop => "desktop",
            Self::Mobile => "mobile",
            Self::Tv => "tv",
        }
    }

    /// Returns a human-readable suffix for default device names.
    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Tui => "TUI",
            Self::Desktop => "Desktop",
            Self::Mobile => "Mobile",
            Self::Tv => "TV",
        }
    }
}

/// Configured Claveso server profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerProfile {
    /// Stable local profile identifier.
    pub id: ProfileId,
    /// User-facing label for the profile.
    pub label: String,
    /// Normalized server base URL.
    pub base_url: String,
    /// Signed-in username for this profile.
    pub username: String,
}

/// Lowest accepted `ReplayGain` preamp offset in dB.
pub const MIN_PREAMP_DB: f64 = -12.0;

/// Highest accepted `ReplayGain` preamp offset in dB.
pub const MAX_PREAMP_DB: f64 = 12.0;

/// Preferred audio streaming quality.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AudioQuality {
    /// Stream the original file directly with HTTP Range support.
    #[default]
    Original,
    /// Stream a server-advertised transcode profile (e.g. `opus-128`, `aac-256`).
    Transcode {
        /// Profile identifier matching `ServerInfo.transcode_profiles`.
        profile: String,
    },
    /// Let the server negotiate direct playback or the best profile within its highest advertised bitrate.
    Auto,
}

/// `ReplayGain` 2.0 normalization mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayGainMode {
    /// Do not apply loudness normalization.
    Off,
    /// Normalize per track.
    #[default]
    Track,
    /// Normalize per album, falling back to track gain when unavailable.
    Album,
}

/// Where client tokens are stored, chosen in `config.toml` under `[secrets]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretBackend {
    /// Native OS keyring (macOS Keychain, Linux `SecretService`, Windows Credential Manager).
    #[default]
    Keyring,
    /// Owner-only `0600` JSON file in the data directory, for hosts without a keyring.
    File,
}

/// Runtime configuration passed to [`crate::Core::start`].
#[derive(Debug, Clone, PartialEq)]
pub struct CoreConfig {
    /// Client flavor isolating this client's device token.
    pub client_flavor: ClientFlavor,
    /// Device name reported during sign-in.
    pub device_name: String,
    /// Whether this client renders local audio (`player: true` in Connect).
    pub player_mode: bool,
    /// Directory for persistent local state (SQLite outbox and metadata).
    pub data_dir: PathBuf,
    /// Directory for disposable cache files (album covers).
    pub cache_dir: PathBuf,
    /// Optional shared `config.toml` path loaded at startup and updated on preference changes.
    pub settings_file: Option<PathBuf>,
    /// Initial audio streaming quality preference.
    pub audio_quality: AudioQuality,
    /// Initial `ReplayGain` mode.
    pub replay_gain_mode: ReplayGainMode,
    /// Initial `ReplayGain` preamp offset in dB.
    pub preamp_db: f64,
    /// OS interface language, used until the user picks one.
    pub system_locale: Locale,
}

impl CoreConfig {
    /// Returns a builder with defaults for `client_flavor`, `data_dir`, and `cache_dir`.
    #[must_use]
    pub fn builder(
        client_flavor: ClientFlavor,
        data_dir: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
    ) -> CoreConfigBuilder {
        let device_name = format!("Claveso ({})", client_flavor.display_label());
        CoreConfigBuilder {
            client_flavor,
            device_name,
            player_mode: true,
            data_dir: data_dir.into(),
            cache_dir: cache_dir.into(),
            settings_file: None,
            audio_quality: AudioQuality::default(),
            replay_gain_mode: ReplayGainMode::default(),
            preamp_db: 0.0,
            system_locale: Locale::default(),
        }
    }
}

/// Builder for [`CoreConfig`].
#[derive(Debug, Clone)]
pub struct CoreConfigBuilder {
    client_flavor: ClientFlavor,
    device_name: String,
    player_mode: bool,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    settings_file: Option<PathBuf>,
    audio_quality: AudioQuality,
    replay_gain_mode: ReplayGainMode,
    preamp_db: f64,
    system_locale: Locale,
}

impl CoreConfigBuilder {
    /// Sets the device name reported when registering with the server.
    #[must_use]
    pub fn device_name(mut self, device_name: impl Into<String>) -> Self {
        self.device_name = device_name.into();
        self
    }

    /// Sets whether this client joins Connect as an audio player (`true`) or remote (`false`).
    #[must_use]
    pub const fn player_mode(mut self, player_mode: bool) -> Self {
        self.player_mode = player_mode;
        self
    }

    /// Sets the shared `config.toml` path read at startup and updated on preference changes.
    #[must_use]
    pub fn settings_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.settings_file = Some(path.into());
        self
    }

    /// Sets the initial audio quality preference.
    #[must_use]
    pub fn audio_quality(mut self, audio_quality: AudioQuality) -> Self {
        self.audio_quality = audio_quality;
        self
    }

    /// Sets the initial `ReplayGain` mode and preamp in dB.
    #[must_use]
    pub const fn replay_gain(mut self, mode: ReplayGainMode, preamp_db: f64) -> Self {
        self.replay_gain_mode = mode;
        self.preamp_db = preamp_db;
        self
    }

    /// Sets the OS interface language used until the user picks one.
    #[must_use]
    pub const fn system_locale(mut self, locale: Locale) -> Self {
        self.system_locale = locale;
        self
    }

    /// Validates and builds [`CoreConfig`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidConfig`] when `device_name` is blank or `preamp_db` is non-finite.
    pub fn build(self) -> Result<CoreConfig, CoreError> {
        if self.device_name.trim().is_empty() {
            return Err(CoreError::InvalidConfig(
                "device_name must not be empty".to_owned(),
            ));
        }
        if !self.preamp_db.is_finite() || !(MIN_PREAMP_DB..=MAX_PREAMP_DB).contains(&self.preamp_db)
        {
            return Err(CoreError::InvalidConfig(
                "preamp_db must be finite and within -12..=12 dB".to_owned(),
            ));
        }
        Ok(CoreConfig {
            client_flavor: self.client_flavor,
            device_name: self.device_name,
            player_mode: self.player_mode,
            data_dir: self.data_dir,
            cache_dir: self.cache_dir,
            settings_file: self.settings_file,
            audio_quality: self.audio_quality,
            replay_gain_mode: self.replay_gain_mode,
            preamp_db: self.preamp_db,
            system_locale: self.system_locale,
        })
    }
}
