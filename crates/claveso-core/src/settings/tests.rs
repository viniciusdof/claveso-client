use std::fs;
use std::path::Path;

use super::*;
use crate::CoreError;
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
    assert!(body.contains("waveform = true"));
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
    assert_eq!(settings.secret_backend(), SecretBackend::Keyring);
    Ok(())
}

#[test]
fn device_buffer_step_cache_and_log_keys_default_and_parse() -> Result<(), CoreError> {
    let defaults = UserSettings::default();
    assert_eq!(defaults.output_device(), None);
    assert_eq!(defaults.buffer_ms(), 500);
    assert_eq!(defaults.readahead_bytes(), 8 * MIB);
    assert_eq!(defaults.seek_step_ms(), 10_000);
    assert_eq!(defaults.volume_step(), 5);
    assert_eq!(defaults.cache_max_bytes(), 200 * 1024 * 1024);
    assert_eq!(defaults.log_max_days(), 7);

    let path = temp_root("settings-new-keys").join("config.toml");
    write_file(
        &path,
        "[audio]\noutput_device = \"USB DAC\"\nbuffer_ms = 250\nreadahead_mb = 16\n\n\
             [playback]\nseek_step_secs = 30\nvolume_step = 10\n\n\
             [cache]\nmax_size_mb = 50\n\n[logging]\nmax_days = 3\n",
    )?;
    let settings = UserSettings::load(&path)?
        .ok_or_else(|| CoreError::Storage("settings file missing".to_owned()))?;
    assert_eq!(settings.output_device(), Some("USB DAC"));
    assert_eq!(settings.buffer_ms(), 250);
    assert_eq!(settings.readahead_bytes(), 16 * MIB);
    assert_eq!(settings.seek_step_ms(), 30_000);
    assert_eq!(settings.volume_step(), 10);
    assert_eq!(settings.cache_max_bytes(), 50 * 1024 * 1024);
    assert_eq!(settings.log_max_days(), 3);
    Ok(())
}

#[test]
fn out_of_range_values_name_their_key() {
    let path = temp_root("settings-ranges").join("config.toml");
    for (body, key) in [
        ("[audio]\nbuffer_ms = 10\n", "audio.buffer_ms"),
        ("[audio]\nreadahead_mb = 0\n", "audio.readahead_mb"),
        ("[audio]\noutput_device = \" \"\n", "audio.output_device"),
        (
            "[playback]\nseek_step_secs = 0\n",
            "playback.seek_step_secs",
        ),
        ("[playback]\nvolume_step = 51\n", "playback.volume_step"),
        ("[cache]\nmax_size_mb = 0\n", "cache.max_size_mb"),
        ("[logging]\nmax_days = 0\n", "logging.max_days"),
    ] {
        assert!(write_file(&path, body).is_ok());
        let err = UserSettings::load(&path).err();
        assert!(
            matches!(&err, Some(CoreError::InvalidConfig(message)) if message.contains(key)),
            "{body}: {err:?}"
        );
    }
}

#[test]
fn secret_backend_is_read_and_validated() -> Result<(), CoreError> {
    let path = temp_root("settings-secrets").join("config.toml");
    write_file(&path, "[secrets]\nbackend = \"file\"\n")?;
    let settings = UserSettings::load(&path)?
        .ok_or_else(|| CoreError::Storage("settings file missing".to_owned()))?;
    assert_eq!(settings.secret_backend(), SecretBackend::File);

    write_file(&path, "[secrets]\nbackend = \"plaintext\"\n")?;
    assert!(matches!(
        UserSettings::load(&path),
        Err(CoreError::InvalidConfig(_))
    ));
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

#[test]
fn auto_quality_roundtrips_through_config() -> Result<(), CoreError> {
    let path = temp_root("settings-auto").join("config.toml");
    write_file(&path, "[audio]\nquality = \"auto\"\n")?;
    let mut store = SettingsStore::load(Some(path.clone()), UserSettings::default())?;
    assert_eq!(store.current().audio_quality()?, AudioQuality::Auto);
    store.update(|settings| {
        settings.set_quality(&AudioQuality::Transcode {
            profile: "opus-128".to_owned(),
        });
    })?;
    store.update(|settings| settings.set_quality(&AudioQuality::Auto))?;
    let disk = UserSettings::load(&path)?
        .ok_or_else(|| CoreError::Storage("settings file missing".to_owned()))?;
    assert_eq!(disk.audio_quality()?, AudioQuality::Auto);
    let body = fs::read_to_string(&path).map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("quality = \"auto\""), "{body}");
    Ok(())
}
