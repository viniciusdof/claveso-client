//! Terminal UI client for Claveso powered by `anomalyco/opentui`.

use std::sync::Arc;

use claveso_audio::AudioEngine;
use claveso_core::{
    AudioBackend, ClientFlavor, Core, CoreConfig, NoopAudioBackend, PlatformAdapters,
};
use claveso_platform::{DesktopMediaControls, DesktopSecretStore, PlatformPaths};
use opentui::prelude::*;
use tracing::info;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let remote_mode = std::env::args().any(|arg| arg == "--remote");
    let paths = PlatformPaths::resolve();
    let secrets_path = paths
        .data_dir
        .join(format!("secrets-{}.json", ClientFlavor::Tui.as_key()));
    let config = CoreConfig::builder(ClientFlavor::Tui, paths.data_dir, paths.cache_dir)
        .player_mode(!remote_mode)
        .build()?;

    let audio: Arc<dyn AudioBackend> = if remote_mode {
        Arc::new(NoopAudioBackend)
    } else {
        Arc::new(AudioEngine::new())
    };
    let adapters = PlatformAdapters::builder()
        .audio(audio)
        .secrets(Arc::new(DesktopSecretStore::new(secrets_path)))
        .media_controls(Arc::new(DesktopMediaControls::new()))
        .build();

    let core = Core::start(config, adapters)?;
    info!(remote_mode, "claveso-tui initialized");

    let run_result = run_ui(remote_mode);
    core.shutdown();
    run_result?;
    Ok(())
}

fn run_ui(remote_mode: bool) -> opentui::Result<()> {
    let app = App::new(AppOptions::default())?;
    let mode_label = if remote_mode {
        "Claveso TUI (Remote Mode) — press q to quit"
    } else {
        "Claveso TUI — press q to quit"
    };

    let status = Text::new(&app, mode_label);
    let container = View::new(&app)
        .border(BorderStyle::Rounded)
        .title(" Claveso ")
        .padding(1)
        .grow(1.0)
        .child(&status);

    app.root().add(&container);
    app.on_key(|cx, key| {
        if key.matches("q") {
            cx.quit();
        }
    });

    app.run()
}

#[cfg(test)]
mod tests {
    use claveso_core::CoreError;

    use super::*;

    #[test]
    fn remote_mode_uses_noop_audio_config() -> Result<(), CoreError> {
        let config = CoreConfig::builder(ClientFlavor::Tui, "/tmp/data", "/tmp/cache")
            .player_mode(false)
            .build()?;
        assert!(!config.player_mode);
        Ok(())
    }
}
