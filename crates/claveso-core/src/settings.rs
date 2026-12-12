//! Persisted user preferences stored in the shared `config.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::config::{
    AudioQuality, ClientFlavor, CoreConfig, MAX_PREAMP_DB, MIN_PREAMP_DB, ReplayGainMode,
};
use crate::file::write_atomic;
use crate::theme::ThemeVariant;

const MAX_SETTINGS_BYTES: u64 = 64 * 1024;

/// User preferences shared by every client on this machine.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserSettings {
    audio: AudioSettings,
    ui: UiSettings,
    logging: LoggingSettings,
    devices: DeviceNames,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AudioSettings {
    quality: QualitySetting,
    transcode_profile: Option<String>,
    replay_gain: ReplayGainMode,
    preamp_db: f64,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            quality: QualitySetting::default(),
            transcode_profile: None,
            replay_gain: ReplayGainMode::default(),
            preamp_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum QualitySetting {
    #[default]
    Original,
    Transcode,
}

impl AudioSettings {
    fn quality(&self) -> Result<AudioQuality, CoreError> {
        match self.quality {
            QualitySetting::Original => Ok(AudioQuality::Original),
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct UiSettings {
    theme: ThemeVariant,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LoggingSettings {
    filter: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DeviceNames {
    tui: Option<String>,
    desktop: Option<String>,
}

impl UserSettings {
    /// Reads the shared settings file, returning `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InvalidConfig`] for an oversized or invalid file, and
    /// [`CoreError::Storage`] when the file cannot be read.
    pub fn load(path: &Path) -> Result<Option<Self>, CoreError> {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(CoreError::Storage(err.to_string())),
        };
        if metadata.len() > MAX_SETTINGS_BYTES {
            return Err(CoreError::InvalidConfig(format!(
                "{} exceeds the {} byte limit",
                path.display(),
                MAX_SETTINGS_BYTES
            )));
        }
        let body = fs::read_to_string(path).map_err(|err| CoreError::Storage(err.to_string()))?;
        let settings: Self = toml::from_str(&body)
            .map_err(|err| CoreError::InvalidConfig(format!("{}: {err}", path.display())))?;
        settings.validate()?;
        Ok(Some(settings))
    }

    /// Returns the persisted theme variant.
    #[must_use]
    pub fn theme(&self) -> ThemeVariant {
        self.ui.theme
    }

    /// Returns the configured log filter directives.
    #[must_use]
    pub fn log_filter(&self) -> Option<&str> {
        self.logging.filter.as_deref()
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
            },
            ..Self::default()
        }
    }

    pub(crate) fn set_quality(&mut self, quality: &AudioQuality) {
        match quality {
            AudioQuality::Original => self.audio.quality = QualitySetting::Original,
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

    fn validate(&self) -> Result<(), CoreError> {
        self.audio.quality()?;
        if !self.audio.preamp_db.is_finite()
            || !(MIN_PREAMP_DB..=MAX_PREAMP_DB).contains(&self.audio.preamp_db)
        {
            return Err(CoreError::InvalidConfig(
                "audio.preamp_db must be finite and within -12..=12 dB".to_owned(),
            ));
        }
        if self
            .devices
            .tui
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
            || self
                .devices
                .desktop
                .as_deref()
                .is_some_and(|name| name.trim().is_empty())
        {
            return Err(CoreError::InvalidConfig(
                "device names must not be empty".to_owned(),
            ));
        }
        Ok(())
    }

    fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|err| CoreError::Storage(err.to_string()))?;
        }
        let body = toml::to_string_pretty(self)
            .map_err(|err| CoreError::Storage(format!("config.toml: {err}")))?;
        write_atomic(path, body.as_bytes())
    }
}

pub(crate) struct SettingsStore {
    path: Option<PathBuf>,
    current: UserSettings,
}

impl SettingsStore {
    pub(crate) fn load(path: Option<PathBuf>, base: UserSettings) -> Result<Self, CoreError> {
        let current = match &path {
            Some(path) => UserSettings::load(path)?.unwrap_or(base),
            None => base,
        };
        Ok(Self { path, current })
    }

    pub(crate) fn current(&self) -> &UserSettings {
        &self.current
    }

    pub(crate) fn update(
        &mut self,
        mut change: impl FnMut(&mut UserSettings),
    ) -> Result<(), CoreError> {
        let Some(path) = self.path.clone() else {
            let mut next = self.current.clone();
            change(&mut next);
            next.validate()?;
            self.current = next;
            return Ok(());
        };
        let lock = SettingsLock::acquire(&path)?;
        let updated = self.update_locked(&path, &mut change);
        self.current = updated?;
        drop(lock);
        Ok(())
    }

    fn update_locked(
        &self,
        path: &Path,
        change: &mut impl FnMut(&mut UserSettings),
    ) -> Result<UserSettings, CoreError> {
        let mut next = UserSettings::load(path)?.unwrap_or_else(|| self.current.clone());
        change(&mut next);
        next.validate()?;
        next.save(path)?;
        Ok(next)
    }
}

struct SettingsLock {
    file: fs::File,
}

impl SettingsLock {
    fn acquire(path: &Path) -> Result<Self, CoreError> {
        let file_name = path
            .file_name()
            .ok_or_else(|| CoreError::Storage("path has no file name".to_owned()))?;
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|err| CoreError::Storage(err.to_string()))?;
        }
        let lock_path = path.with_file_name(format!("{}.lock", file_name.to_string_lossy()));
        let file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|err| CoreError::Storage(err.to_string()))?;
        file.lock()
            .map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(Self { file })
    }
}

impl Drop for SettingsLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::temp_root;

    fn write_file(path: &Path, body: &str) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| CoreError::Storage(err.to_string()))?;
        }
        fs::write(path, body).map_err(|err| CoreError::Storage(err.to_string()))
    }

    #[test]
    fn defaults_roundtrip_through_toml() -> Result<(), CoreError> {
        let path = temp_root("settings-roundtrip").join("config.toml");
        let settings = UserSettings::default();
        settings.save(&path)?;
        assert_eq!(UserSettings::load(&path)?, Some(settings.clone()));
        let body = fs::read_to_string(&path).map_err(|err| CoreError::Storage(err.to_string()))?;
        assert!(body.contains("quality = \"original\""));
        assert!(body.contains("theme = \"dark\""));
        assert!(body.contains("replay_gain = \"track\""));
        Ok(())
    }

    #[test]
    fn missing_file_returns_none() -> Result<(), CoreError> {
        let path = temp_root("settings-missing").join("config.toml");
        assert_eq!(UserSettings::load(&path)?, None);
        Ok(())
    }

    #[test]
    fn invalid_toml_reports_the_path() {
        let path = temp_root("settings-invalid").join("config.toml");
        assert!(write_file(&path, "[audio\nquality = ").is_ok());
        let err = UserSettings::load(&path).err();
        assert!(
            matches!(err, Some(CoreError::InvalidConfig(message)) if message.contains("config.toml"))
        );
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let path = temp_root("settings-unknown").join("config.toml");
        assert!(write_file(&path, "[audio]\nsurround = \"on\"\n").is_ok());
        assert!(matches!(
            UserSettings::load(&path),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn transcode_requires_a_profile() {
        let path = temp_root("settings-transcode").join("config.toml");
        assert!(write_file(&path, "[audio]\nquality = \"transcode\"\n").is_ok());
        assert!(matches!(
            UserSettings::load(&path),
            Err(CoreError::InvalidConfig(_))
        ));

        assert!(
            write_file(
                &path,
                "[audio]\nquality = \"transcode\"\ntranscode_profile = \"opus-128\"\n"
            )
            .is_ok()
        );
        let settings = UserSettings::load(&path).ok().flatten();
        assert_eq!(
            settings.and_then(|settings| settings.audio_quality().ok()),
            Some(AudioQuality::Transcode {
                profile: "opus-128".to_owned()
            })
        );
    }

    #[test]
    fn non_finite_preamp_is_rejected() {
        let path = temp_root("settings-preamp").join("config.toml");
        assert!(write_file(&path, "[audio]\npreamp_db = nan\n").is_ok());
        assert!(matches!(
            UserSettings::load(&path),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn out_of_range_preamp_is_rejected() {
        let path = temp_root("settings-preamp-range").join("config.toml");
        assert!(write_file(&path, "[audio]\npreamp_db = 13.0\n").is_ok());
        assert!(matches!(
            UserSettings::load(&path),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn oversized_file_is_rejected() {
        let path = temp_root("settings-large").join("config.toml");
        let body = "#".repeat(usize::try_from(MAX_SETTINGS_BYTES).unwrap_or(0) + 1);
        assert!(write_file(&path, &body).is_ok());
        assert!(matches!(
            UserSettings::load(&path),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn device_names_and_log_filter_are_exposed() -> Result<(), CoreError> {
        let path = temp_root("settings-devices").join("config.toml");
        write_file(
            &path,
            "[devices]\ntui = \"Laptop (TUI)\"\ndesktop = \"Laptop (Desktop)\"\n\n[logging]\nfilter = \"warn\"\n",
        )?;
        let settings = UserSettings::load(&path)?
            .ok_or_else(|| CoreError::Storage("settings file missing".to_owned()))?;
        assert_eq!(
            settings.device_name(ClientFlavor::Tui),
            Some("Laptop (TUI)")
        );
        assert_eq!(
            settings.device_name(ClientFlavor::Desktop),
            Some("Laptop (Desktop)")
        );
        assert_eq!(settings.device_name(ClientFlavor::Mobile), None);
        assert_eq!(settings.log_filter(), Some("warn"));
        Ok(())
    }

    #[test]
    fn blank_device_names_are_rejected() {
        let path = temp_root("settings-blank-device").join("config.toml");
        assert!(write_file(&path, "[devices]\ntui = \"  \"\n").is_ok());
        assert!(matches!(
            UserSettings::load(&path),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn update_preserves_fields_changed_on_disk() -> Result<(), CoreError> {
        let path = temp_root("settings-merge").join("config.toml");
        write_file(
            &path,
            "[audio]\nquality = \"transcode\"\ntranscode_profile = \"aac-256\"\n\n[ui]\ntheme = \"light\"\n",
        )?;
        let mut store = SettingsStore::load(Some(path.clone()), UserSettings::default())?;
        store.update(|settings| settings.set_theme(ThemeVariant::Dark))?;

        let disk = UserSettings::load(&path)?
            .ok_or_else(|| CoreError::Storage("settings file disappeared".to_owned()))?;
        assert_eq!(disk.theme(), ThemeVariant::Dark);
        assert_eq!(
            disk.audio_quality()?,
            AudioQuality::Transcode {
                profile: "aac-256".to_owned()
            }
        );
        assert_eq!(store.current().theme(), ThemeVariant::Dark);
        Ok(())
    }

    #[test]
    fn update_without_an_existing_file_keeps_the_loaded_base() -> Result<(), CoreError> {
        let path = temp_root("settings-base").join("config.toml");
        let base = UserSettings::from_config(
            &CoreConfig::builder(ClientFlavor::Tui, "data", "cache")
                .audio_quality(AudioQuality::Transcode {
                    profile: "opus-128".to_owned(),
                })
                .build()?,
        );
        let mut store = SettingsStore::load(Some(path.clone()), base)?;
        store.update(|settings| settings.set_theme(ThemeVariant::Light))?;

        let disk = UserSettings::load(&path)?
            .ok_or_else(|| CoreError::Storage("settings file missing".to_owned()))?;
        assert_eq!(
            disk.audio_quality()?,
            AudioQuality::Transcode {
                profile: "opus-128".to_owned()
            }
        );
        assert_eq!(disk.theme(), ThemeVariant::Light);
        Ok(())
    }

    #[test]
    fn save_leaves_no_temporary_files() -> Result<(), CoreError> {
        let root = temp_root("settings-atomic");
        let path = root.join("config.toml");
        UserSettings::default().save(&path)?;
        let names: Vec<String> = fs::read_dir(&root)
            .map_err(|err| CoreError::Storage(err.to_string()))?
            .map(|entry| {
                entry
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .map_err(|err| CoreError::Storage(err.to_string()))
            })
            .collect::<Result<_, _>>()?;
        assert_eq!(names, vec!["config.toml".to_owned()]);
        Ok(())
    }
}
