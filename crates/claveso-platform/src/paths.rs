//! Platform directory resolution using XDG / OS standard paths.

use std::path::PathBuf;

use claveso_core::CoreError;
use directories::ProjectDirs;

/// Resolved local directories for configuration, persistent data, and disposable cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPaths {
    /// Directory storing configuration files.
    pub config_dir: PathBuf,
    /// Directory storing persistent SQLite data and the optional file secret store.
    pub data_dir: PathBuf,
    /// Directory storing disposable cover and metadata caches.
    pub cache_dir: PathBuf,
    /// Directory storing optional client diagnostic log files.
    pub state_dir: PathBuf,
}

impl PlatformPaths {
    /// Resolves OS-standard application directories.
    ///
    /// `state_dir` is the XDG state directory on Linux and the local data directory on macOS and
    /// Windows, which define no separate state location.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] when the OS reports no home directory.
    pub fn resolve() -> Result<Self, CoreError> {
        let dirs = ProjectDirs::from("com", "viniciusdof", "claveso").ok_or_else(|| {
            CoreError::Storage(
                "cannot resolve the OS application directories: no home directory found".to_owned(),
            )
        })?;
        let data_dir = dirs.data_local_dir().to_path_buf();
        let state_dir = dirs
            .state_dir()
            .map_or_else(|| data_dir.clone(), PathBuf::from);
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir,
            cache_dir: dirs.cache_dir().to_path_buf(),
            state_dir,
        })
    }

    /// Path of the shared user settings file inside [`config_dir`](Self::config_dir).
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
}
