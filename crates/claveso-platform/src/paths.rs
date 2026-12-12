//! Platform directory resolution using XDG / OS standard paths.

use std::path::PathBuf;

use directories::ProjectDirs;

/// Resolved local directories for configuration, persistent data, and disposable cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPaths {
    /// Directory storing configuration files.
    pub config_dir: PathBuf,
    /// Directory storing persistent SQLite data and optional fallback secrets.
    pub data_dir: PathBuf,
    /// Directory storing disposable cover and metadata caches.
    pub cache_dir: PathBuf,
    /// Directory storing optional client diagnostic log files.
    pub state_dir: PathBuf,
}

impl PlatformPaths {
    /// Resolves OS-standard application directories with safe home/temp fallbacks.
    #[must_use]
    pub fn resolve() -> Self {
        if let Some(dirs) = ProjectDirs::from("com", "viniciusdof", "claveso") {
            let data_dir = dirs.data_local_dir().to_path_buf();
            let state_dir = dirs
                .state_dir()
                .map_or_else(|| data_dir.clone(), PathBuf::from);
            return Self {
                config_dir: dirs.config_dir().to_path_buf(),
                data_dir,
                cache_dir: dirs.cache_dir().to_path_buf(),
                state_dir,
            };
        }

        let base = std::env::temp_dir().join("claveso");
        Self {
            config_dir: base.join("config"),
            data_dir: base.join("data"),
            cache_dir: base.join("cache"),
            state_dir: base.join("state"),
        }
    }

    /// Path of the shared user settings file inside [`config_dir`](Self::config_dir).
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
}

/// Returns the shared user settings file path for this machine.
#[must_use]
pub fn config_path() -> PathBuf {
    PlatformPaths::resolve().config_file()
}
