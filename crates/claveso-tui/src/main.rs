//! Terminal UI client for Claveso powered by `anomalyco/opentui`.

mod app;
#[cfg(test)]
mod fixtures;
mod input;
mod overlays;
mod screens;
mod shell;
mod state;
#[cfg(test)]
mod tests;
mod theme;

use std::sync::Arc;

use claveso_audio::{AudioEngine, AudioOptions};
use claveso_core::{AudioBackend, ClientFlavor, Command, Core, NoopAudioBackend, UserSettings};
use opentui::prelude::*;
use tracing::info;

use crate::theme::{Palette, ThemeVariant, variant_from_mode};

struct Args {
    remote_mode: bool,
    theme: Option<ThemeVariant>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        remote_mode: false,
        theme: None,
    };
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--remote" => args.remote_mode = true,
            "--light" => args.theme = Some(ThemeVariant::Light),
            "--dark" => args.theme = Some(ThemeVariant::Dark),
            other => {
                return Err(format!(
                    "unknown argument: {other} (expected --remote, --light, --dark)"
                ));
            }
        }
    }
    Ok(args)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args()?;
    if let Err(err) = claveso_platform::init_file_logging(ClientFlavor::Tui) {
        eprintln!("claveso-tui: file logging disabled: {err}");
    }
    let setup = claveso_platform::desktop_setup(ClientFlavor::Tui)?;
    let dark = Palette::new(ThemeVariant::Dark).to_opentui_theme();
    let light = Palette::new(ThemeVariant::Light).to_opentui_theme();
    let options = match args.theme {
        Some(variant) => AppOptions::default().with_theme(Palette::new(variant).to_opentui_theme()),
        None => AppOptions::default().with_themes(dark, light),
    }
    .with_title("Claveso");
    let app = App::new(options)?;
    let theme = args.theme.unwrap_or_else(|| {
        setup.settings.as_ref().map_or_else(
            || {
                app.theme_mode()
                    .map_or(ThemeVariant::Dark, variant_from_mode)
            },
            UserSettings::theme,
        )
    });

    let config = setup.config.player_mode(!args.remote_mode).build()?;
    let audio: Arc<dyn AudioBackend> = if args.remote_mode {
        Arc::new(NoopAudioBackend)
    } else {
        let options = setup
            .settings
            .as_ref()
            .map_or_else(AudioOptions::default, AudioOptions::from_settings);
        Arc::new(AudioEngine::with_options(options))
    };
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let adapters = setup.adapters.audio(audio).on_wake(wakeup).build();

    let core = Core::start(config, adapters)?;
    info!(remote_mode = args.remote_mode, "claveso-tui initialized");
    let _tui = app::mount(&app, core.clone(), pending, args.remote_mode, theme);
    if args.theme.is_some() {
        let _ = core.dispatch(Command::SetTheme { variant: theme });
    }
    let run_result = app.run();
    core.shutdown();
    run_result?;
    Ok(())
}
