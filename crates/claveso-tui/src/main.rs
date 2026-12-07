//! Terminal UI client for Claveso powered by `anomalyco/opentui`.

mod actions;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod ui;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use claveso_audio::AudioEngine;
use claveso_core::{
    AudioBackend, ClientFlavor, Core, CoreConfig, NoopAudioBackend, PlatformAdapters,
    WakeupCallback,
};
use claveso_platform::{DesktopMediaControls, DesktopSecretStore, PlatformPaths};
use opentui::prelude::*;
use tracing::info;

use crate::theme::{Palette, ThemeVariant};

#[derive(Debug, Clone, Copy)]
pub(crate) struct CoreWakeup;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let remote_mode = args.iter().any(|arg| arg == "--remote");
    let force_light = args.iter().any(|arg| arg == "--light");
    let force_dark = args.iter().any(|arg| arg == "--dark");

    let dark_theme = Palette::terminal_dark().to_opentui_theme();
    let light_theme = Palette::terminal_light().to_opentui_theme();
    let options = if force_light {
        AppOptions::default()
            .with_theme(light_theme)
            .with_title("Claveso")
    } else if force_dark {
        AppOptions::default()
            .with_theme(dark_theme)
            .with_title("Claveso")
    } else {
        AppOptions::default()
            .with_themes(dark_theme, light_theme)
            .with_title("Claveso")
    };

    let app = App::new(options)?;
    let initial_theme = if force_light {
        ThemeVariant::Light
    } else if force_dark {
        ThemeVariant::Dark
    } else {
        app.theme_mode()
            .map_or(ThemeVariant::Dark, ThemeVariant::from_mode)
    };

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
    let (wakeup, wakeup_pending) = build_wakeup(app.proxy());
    let adapters = PlatformAdapters::builder()
        .audio(audio)
        .secrets(Arc::new(DesktopSecretStore::new(secrets_path)))
        .media_controls(Arc::new(DesktopMediaControls::new()))
        .on_wake(wakeup)
        .build();

    let core = Core::start(config, adapters)?;
    info!(remote_mode, "claveso-tui initialized");

    let tui = ui::mount_ui(&app, core.clone(), remote_mode, initial_theme);
    let msg_tui = std::rc::Rc::clone(&tui);
    let msg_pending = Arc::clone(&wakeup_pending);
    app.on_message(move |_cx, _: &CoreWakeup| {
        msg_pending.store(false, Ordering::Release);
        msg_tui.sync_from_core();
    });

    let run_result = app.run();
    core.shutdown();
    run_result?;
    Ok(())
}

pub(crate) fn build_wakeup(proxy: AppProxy) -> (WakeupCallback, Arc<AtomicBool>) {
    let pending = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&pending);
    let callback: WakeupCallback = Arc::new(move || {
        if !flag.swap(true, Ordering::AcqRel) {
            let _ = proxy.send(CoreWakeup);
        }
    });
    (callback, pending)
}
