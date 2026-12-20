//! Desktop and TUI platform adapters for `claveso-core`.

/// System browser launcher.
pub mod browser;
pub mod desktop;
mod logging;
pub mod media;
pub mod paths;
pub mod secrets;

pub use browser::open_browser;
pub use desktop::{DesktopSetup, desktop_setup, desktop_setup_with_media};
pub use logging::{LOG_ENV, init_file_logging};
pub use media::DesktopMediaControls;
pub use paths::PlatformPaths;
pub use secrets::{FileSecretStore, KeyringSecretStore};

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use claveso_core::{ClientFlavor, CoreError, ProfileId, SecretKey, SecretStore};

    use super::*;

    fn unique_secret_file() -> std::path::PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("claveso-platform-test-{}-{id}", std::process::id()))
            .join("secrets.json")
    }

    #[test]
    fn file_secret_store_roundtrips_and_enforces_0600_permissions() -> Result<(), CoreError> {
        let path = unique_secret_file();
        let store = FileSecretStore::new(&path);
        let tui_key = SecretKey::new(ProfileId::new("local")?, ClientFlavor::Tui);
        let desktop_key = SecretKey::new(ProfileId::new("local")?, ClientFlavor::Desktop);

        assert_eq!(store.get(&tui_key)?, None);
        store.set(&tui_key, "tui-token")?;
        store.set(&desktop_key, "desktop-token")?;
        assert_eq!(store.get(&tui_key)?.as_deref(), Some("tui-token"));
        assert_eq!(store.get(&desktop_key)?.as_deref(), Some("desktop-token"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let meta =
                fs::metadata(&path).map_err(|err| CoreError::SecretStore(err.to_string()))?;
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }

        store.delete(&tui_key)?;
        assert_eq!(store.get(&tui_key)?, None);
        assert_eq!(store.get(&desktop_key)?.as_deref(), Some("desktop-token"));

        if let Some(parent) = path.parent() {
            let _ = fs::remove_dir_all(parent);
        }
        Ok(())
    }

    #[test]
    fn platform_paths_resolve_outside_the_temp_dir() -> Result<(), CoreError> {
        let paths = PlatformPaths::resolve()?;
        let temp = std::env::temp_dir();
        for dir in [
            &paths.config_dir,
            &paths.data_dir,
            &paths.cache_dir,
            &paths.state_dir,
        ] {
            assert!(dir.is_absolute());
            assert!(!dir.starts_with(&temp));
        }
        Ok(())
    }
}
