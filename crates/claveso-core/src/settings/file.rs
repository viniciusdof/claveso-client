//! Reads and writes `config.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::CoreError;
use crate::file::write_atomic;

use super::{MAX_SETTINGS_BYTES, UserSettings};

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

    pub(crate) fn save(&self, path: &Path) -> Result<(), CoreError> {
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
