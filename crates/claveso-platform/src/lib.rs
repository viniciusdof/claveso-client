//! Desktop and TUI platform adapters for `claveso-core`.

use std::path::PathBuf;

use claveso_core::{
    CoreError, InMemorySecretStore, MediaCommandSink, MediaControls, MediaMetadata,
    MediaPlaybackState, SecretKey, SecretStore,
};
use tracing::debug;

/// Resolved local directories for configuration, persistent data, and disposable cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPaths {
    /// Directory storing configuration files.
    pub config_dir: PathBuf,
    /// Directory storing persistent SQLite data.
    pub data_dir: PathBuf,
    /// Directory storing disposable cover and metadata caches.
    pub cache_dir: PathBuf,
}

impl PlatformPaths {
    /// Resolves default application directories under XDG or home fallbacks.
    #[must_use]
    pub fn resolve() -> Self {
        let home = std::env::var_os("HOME").map_or_else(std::env::temp_dir, PathBuf::from);
        let config_root =
            std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
        let data_root = std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home.join(".local/share"), PathBuf::from);
        let cache_root =
            std::env::var_os("XDG_CACHE_HOME").map_or_else(|| home.join(".cache"), PathBuf::from);

        Self {
            config_dir: config_root.join("claveso"),
            data_dir: data_root.join("claveso"),
            cache_dir: cache_root.join("claveso"),
        }
    }
}

/// Desktop [`SecretStore`] backed by OS keyring with `0600` file fallback (wired in Milestone 2).
#[derive(Debug, Default)]
pub struct DesktopSecretStore {
    inner: InMemorySecretStore,
}

impl DesktopSecretStore {
    /// Creates a new [`DesktopSecretStore`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for DesktopSecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError> {
        self.inner.get(key)
    }

    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError> {
        debug!(key = %key.as_storage_id(), "storing client token");
        self.inner.set(key, token)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), CoreError> {
        debug!(key = %key.as_storage_id(), "deleting client token");
        self.inner.delete(key)
    }
}

/// Desktop OS [`MediaControls`] adapter (MPRIS / Now Playing / SMTC, wired in Milestone 2).
#[derive(Debug, Default)]
pub struct DesktopMediaControls;

impl DesktopMediaControls {
    /// Creates a new [`DesktopMediaControls`] adapter.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl MediaControls for DesktopMediaControls {
    fn set_command_sink(&self, _sink: MediaCommandSink) {}

    fn set_metadata(&self, metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        debug!(
            has_metadata = metadata.is_some(),
            "OS media metadata updated"
        );
        Ok(())
    }

    fn set_playback(&self, state: MediaPlaybackState) -> Result<(), CoreError> {
        debug!(?state, "OS media playback updated");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use claveso_core::{ClientFlavor, ProfileId};

    use super::*;

    #[test]
    fn secret_store_roundtrips_and_deletes() -> Result<(), CoreError> {
        let store = DesktopSecretStore::new();
        let key = SecretKey::new(ProfileId::new("local")?, ClientFlavor::Tui);
        assert_eq!(store.get(&key)?, None);
        store.set(&key, "token-123")?;
        assert_eq!(store.get(&key)?.as_deref(), Some("token-123"));
        store.delete(&key)?;
        assert_eq!(store.get(&key)?, None);
        Ok(())
    }
}
