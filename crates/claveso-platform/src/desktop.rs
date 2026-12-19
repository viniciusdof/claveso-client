//! Desktop wiring shared by every desktop frontend.

use std::sync::Arc;

use claveso_core::i18n::Locale;
use claveso_core::{
    ClientFlavor, CoreConfig, CoreConfigBuilder, CoreError, PlatformAdapters,
    PlatformAdaptersBuilder, SecretBackend, SecretStore, UserSettings,
};

use crate::{DesktopMediaControls, FileSecretStore, KeyringSecretStore, PlatformPaths};

/// Core config and adapters pre-wired with desktop paths, secrets, and media controls.
pub struct DesktopSetup {
    /// Config builder rooted at the platform data and cache directories, with the OS language.
    pub config: CoreConfigBuilder,
    /// Adapters with the configured secret store and OS media controls; audio and wakeup are left to the frontend.
    pub adapters: PlatformAdaptersBuilder,
    /// Settings read from `config.toml` at startup; `None` when the file does not exist.
    pub settings: Option<UserSettings>,
}

/// Builds the desktop setup for `flavor`.
///
/// # Errors
///
/// Returns [`CoreError::Storage`] when the OS directories cannot be resolved, and
/// [`CoreError::InvalidConfig`] or [`CoreError::Storage`] when `config.toml` cannot be read.
pub fn desktop_setup(flavor: ClientFlavor) -> Result<DesktopSetup, CoreError> {
    desktop_setup_with_media(flavor, Arc::new(DesktopMediaControls::new()))
}

/// Builds the desktop setup for `flavor` using a caller-owned [`DesktopMediaControls`] bridge.
///
/// # Errors
///
/// Returns [`CoreError::Storage`] when the OS directories cannot be resolved, and
/// [`CoreError::InvalidConfig`] or [`CoreError::Storage`] when `config.toml` cannot be read.
pub fn desktop_setup_with_media(
    flavor: ClientFlavor,
    media_controls: Arc<DesktopMediaControls>,
) -> Result<DesktopSetup, CoreError> {
    let paths = PlatformPaths::resolve()?;
    let settings_file = paths.config_file();
    let settings = UserSettings::load(&settings_file)?;
    let backend = settings
        .as_ref()
        .map_or_else(SecretBackend::default, UserSettings::secret_backend);
    let secrets: Arc<dyn SecretStore> = match backend {
        SecretBackend::Keyring => Arc::new(KeyringSecretStore::new()),
        SecretBackend::File => Arc::new(FileSecretStore::new(
            paths
                .data_dir
                .join(format!("secrets-{}.json", flavor.as_key())),
        )),
    };
    Ok(DesktopSetup {
        config: CoreConfig::builder(flavor, paths.data_dir, paths.cache_dir)
            .settings_file(settings_file)
            .system_locale(Locale::negotiate(sys_locale::get_locales()).unwrap_or_default()),
        adapters: PlatformAdapters::builder(secrets).media_controls(media_controls),
        settings,
    })
}
