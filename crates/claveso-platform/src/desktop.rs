//! Desktop wiring shared by every desktop frontend.

use std::sync::Arc;

use claveso_core::{
    ClientFlavor, CoreConfig, CoreConfigBuilder, PlatformAdapters, PlatformAdaptersBuilder,
};

use crate::{DesktopMediaControls, DesktopSecretStore, PlatformPaths};

/// Core config and adapters pre-wired with desktop paths, secrets, and media controls.
pub struct DesktopSetup {
    /// Config builder rooted at the platform data and cache directories.
    pub config: CoreConfigBuilder,
    /// Adapters with the desktop secret store and OS media controls; audio and wakeup are left to the frontend.
    pub adapters: PlatformAdaptersBuilder,
}

/// Builds the desktop setup for `flavor`.
#[must_use]
pub fn desktop_setup(flavor: ClientFlavor) -> DesktopSetup {
    desktop_setup_with_media(flavor, Arc::new(DesktopMediaControls::new()))
}

/// Builds the desktop setup for `flavor` using a caller-owned [`DesktopMediaControls`] bridge.
#[must_use]
pub fn desktop_setup_with_media(
    flavor: ClientFlavor,
    media_controls: Arc<DesktopMediaControls>,
) -> DesktopSetup {
    let paths = PlatformPaths::resolve();
    let secrets_path = paths
        .data_dir
        .join(format!("secrets-{}.json", flavor.as_key()));
    let settings_file = paths.config_file();
    DesktopSetup {
        config: CoreConfig::builder(flavor, paths.data_dir, paths.cache_dir)
            .settings_file(settings_file),
        adapters: PlatformAdapters::builder()
            .secrets(Arc::new(DesktopSecretStore::new(secrets_path)))
            .media_controls(media_controls),
    }
}
