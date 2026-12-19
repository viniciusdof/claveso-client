//! Desktop GUI client for Claveso powered by `anomalyco/rune`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(any(test, feature = "scenes"))]
mod fixtures;
mod icons;
mod input;
mod overlays;
#[cfg(feature = "scenes")]
mod scenes;
mod screens;
mod shell;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod widgets;

use std::sync::Arc;
use std::time::Duration;

use claveso_audio::{AudioEngine, AudioOptions};
use claveso_core::{ClientFlavor, Core};
use claveso_platform::DesktopMediaControls;
use rune::raw_window_handle::RawWindowHandle;
use rune::{AppSpec, KeyEvent, Tx, Waker};
use tracing::{error, info};

use crate::state::{AppState, Banner};
use crate::theme::{size, space};

const MIN_TICK: Duration = Duration::from_millis(50);

/// Same OFL faces `claveso-server` serves as woff2; Rune only loads TrueType/OpenType.
const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/InstrumentSans[wdth,wght].ttf"),
    include_bytes!("../assets/fonts/MartianMono[wdth,wght].ttf"),
];

fn setup(state: &mut AppState, waker: Waker) {
    state.attach_image_cache(waker.clone());
    // Hot patches and scenes re-enter setup with a live core; starting another would fork Connect.
    if state.core.is_some() {
        return;
    }
    let setup = match state.media_controls.clone() {
        Some(media) => claveso_platform::desktop_setup_with_media(ClientFlavor::Desktop, media),
        None => claveso_platform::desktop_setup(ClientFlavor::Desktop),
    };
    let setup = match setup {
        Ok(setup) => setup,
        Err(err) => {
            error!(?err, "failed to read desktop settings");
            state.banner = Some(Banner::Error(err.message(state.locale())));
            return;
        }
    };
    let config = match setup.config.player_mode(true).build() {
        Ok(cfg) => cfg,
        Err(err) => {
            error!(?err, "failed to build CoreConfig");
            state.banner = Some(Banner::Error(err.message(state.locale())));
            return;
        }
    };
    let audio_options = setup
        .settings
        .as_ref()
        .map_or_else(AudioOptions::default, AudioOptions::from_settings);
    let adapters = setup
        .adapters
        .audio(Arc::new(AudioEngine::with_options(audio_options)))
        .on_wake(waker)
        .build();

    match Core::start(config, adapters) {
        Ok(core) => {
            info!("claveso-desktop initialized");
            state.attach_core(core);
        }
        Err(err) => {
            error!(?err, "failed to start claveso-core");
            state.banner = Some(Banner::Error(err.message(state.locale())));
        }
    }
}

fn poll(state: &mut AppState, _now: f64, tx: &mut Tx) -> bool {
    let changed = state.poll_core();
    if !state.is_playing() {
        state.playback_second = None;
        return changed;
    }
    let position_ms = state.snapshot.current_position_ms().unwrap_or(0);
    let wait = Duration::from_millis(1_000 - position_ms % 1_000).max(MIN_TICK);
    tx.wake_after(wait);
    let second = position_ms / 1_000;
    let tick = state.playback_second != Some(second);
    state.playback_second = Some(second);
    changed || tick
}

fn on_key(state: &mut AppState, event: &KeyEvent, _tx: &mut Tx) -> bool {
    input::handle_key(state, event)
}

fn main() {
    if let Err(err) = claveso_platform::init_file_logging(ClientFlavor::Desktop) {
        eprintln!("claveso-desktop: file logging disabled: {err}");
    }
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);

    let media_controls = Arc::new(DesktopMediaControls::new());
    let media_for_state = Arc::clone(&media_controls);
    let media_for_attach = Arc::clone(&media_controls);
    let media_for_detach = media_controls;

    let titlebar = rune::Titlebar::new(space::LG + size::BAR_H).traffic_lights(
        space::LG + space::XS + space::MD,
        space::LG + (size::BAR_H - rune::Chrome::TRAFFIC_LIGHT) / 2.0,
    );
    rune::App::new(AppSpec::<AppState> {
        min_size: Some((960.0, 640.0)),
        fonts: FONTS,
        families: ("Instrument Sans", "Martian Mono"),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        #[cfg(feature = "scenes")]
        scenes: scenes::SCENES,
        ..AppSpec::new("Claveso", (1440.0, 900.0), AppState::default, shell::view)
    })
    .init(move || AppState::with_media_controls(media_for_state))
    .on_window(move |window| {
        let _ = window.with_raw_handle(|handle| {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                media_for_attach.attach_hwnd(win32.hwnd);
            }
        });
    })
    .on_window_released(move |_| {
        media_for_detach.detach_hwnd();
    })
    .titlebar(titlebar)
    .run();
}
