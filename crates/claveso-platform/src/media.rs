//! Desktop OS media controls bridge (MPRIS / macOS Now Playing / Windows SMTC).

use std::num::NonZeroIsize;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use claveso_core::{
    CoreError, MediaCommand, MediaCommandSink, MediaControls, MediaMetadata, MediaPlaybackState,
};
use souvlaki::{
    MediaControlEvent, MediaControls as OsMediaControls, MediaMetadata as OsMediaMetadata,
    MediaPlayback as OsMediaPlayback, MediaPosition, PlatformConfig,
};
use tracing::debug;

struct MediaState {
    controls: Option<OsMediaControls>,
    sink: Option<MediaCommandSink>,
    metadata: Option<MediaMetadata>,
    playback: MediaPlaybackState,
}

/// Desktop [`MediaControls`] backed by `souvlaki`, degrading cleanly when unavailable.
pub struct DesktopMediaControls {
    state: Mutex<MediaState>,
}

impl std::fmt::Debug for DesktopMediaControls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let active = self
            .state
            .lock()
            .is_ok_and(|guard| guard.controls.is_some());
        f.debug_struct("DesktopMediaControls")
            .field("active", &active)
            .finish()
    }
}

impl Default for DesktopMediaControls {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopMediaControls {
    /// Initializes OS media controls, falling back to a no-op when no session/window exists.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MediaState {
                controls: create_controls(None),
                sink: None,
                metadata: None,
                playback: MediaPlaybackState::Stopped,
            }),
        }
    }

    /// Binds OS media controls to a native Win32 window handle on Windows.
    pub fn attach_hwnd(&self, hwnd: NonZeroIsize) {
        #[cfg(target_os = "windows")]
        {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state.controls = None;
            let Some(mut controls) = create_controls(Some(hwnd)) else {
                return;
            };
            if let Some(sink) = state.sink.clone() {
                attach_sink(&mut controls, sink);
            }
            if state.metadata.is_some()
                && let Err(err) = apply_metadata(&mut controls, state.metadata.as_ref())
            {
                debug!(?err, "failed to replay metadata after attaching HWND");
            }
            if state.playback != MediaPlaybackState::Stopped
                && let Err(err) = apply_playback(&mut controls, state.playback)
            {
                debug!(?err, "failed to replay playback state after attaching HWND");
            }
            state.controls = Some(controls);
        }
        #[cfg(not(target_os = "windows"))]
        let _ = hwnd;
    }

    /// Releases the Win32 window binding before the native window is destroyed.
    pub fn detach_hwnd(&self) {
        #[cfg(target_os = "windows")]
        {
            if let Ok(mut state) = self.state.lock() {
                state.controls = None;
            }
        }
    }
}

impl MediaControls for DesktopMediaControls {
    fn set_command_sink(&self, sink: MediaCommandSink) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.sink = Some(sink.clone());
        if let Some(controls) = state.controls.as_mut() {
            attach_sink(controls, sink);
        }
    }

    fn set_metadata(&self, metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| CoreError::MediaControls("media controls lock poisoned".to_owned()))?;
        state.metadata = metadata.cloned();
        let Some(controls) = state.controls.as_mut() else {
            return Ok(());
        };
        apply_metadata(controls, metadata)
    }

    fn set_playback(&self, playback: MediaPlaybackState) -> Result<(), CoreError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| CoreError::MediaControls("media controls lock poisoned".to_owned()))?;
        state.playback = playback;
        let Some(controls) = state.controls.as_mut() else {
            return Ok(());
        };
        apply_playback(controls, playback)
    }
}

fn create_controls(hwnd: Option<NonZeroIsize>) -> Option<OsMediaControls> {
    #[cfg(target_os = "windows")]
    let raw_hwnd = match hwnd {
        Some(handle) => Some(std::ptr::without_provenance_mut(
            handle.get().cast_unsigned(),
        )),
        None => {
            debug!("OS media controls deferred until a native window handle is attached");
            return None;
        }
    };
    #[cfg(not(target_os = "windows"))]
    let raw_hwnd = {
        let _ = hwnd;
        None
    };

    let config = PlatformConfig {
        dbus_name: "org.claveso.client",
        display_name: "Claveso",
        hwnd: raw_hwnd,
    };
    match OsMediaControls::new(config) {
        Ok(controls) => Some(controls),
        Err(err) => {
            debug!(
                ?err,
                "OS media controls unavailable; running without bridge"
            );
            None
        }
    }
}

fn attach_sink(controls: &mut OsMediaControls, sink: MediaCommandSink) {
    if let Err(err) = controls.attach(move |event| {
        if let Some(command) = map_event(&event) {
            sink(command);
        }
    }) {
        debug!(?err, "failed to attach OS media controls callback");
    }
}

fn apply_metadata(
    controls: &mut OsMediaControls,
    metadata: Option<&MediaMetadata>,
) -> Result<(), CoreError> {
    let cover_url = metadata
        .and_then(|m| m.cover_path.as_deref())
        .and_then(format_cover_url);
    let os_meta = metadata.map_or_else(OsMediaMetadata::default, |m| OsMediaMetadata {
        title: Some(m.title.as_str()),
        artist: Some(m.artist.as_str()),
        album: m.album.as_deref(),
        duration: m.duration_ms.map(Duration::from_millis),
        cover_url: cover_url.as_deref(),
    });
    controls
        .set_metadata(os_meta)
        .map_err(|err| CoreError::MediaControls(format!("{err:?}")))
}

fn apply_playback(
    controls: &mut OsMediaControls,
    state: MediaPlaybackState,
) -> Result<(), CoreError> {
    let os_state = match state {
        MediaPlaybackState::Stopped => OsMediaPlayback::Stopped,
        MediaPlaybackState::Playing { position_ms } => OsMediaPlayback::Playing {
            progress: Some(MediaPosition(Duration::from_millis(position_ms))),
        },
        MediaPlaybackState::Paused { position_ms } => OsMediaPlayback::Paused {
            progress: Some(MediaPosition(Duration::from_millis(position_ms))),
        },
    };
    controls
        .set_playback(os_state)
        .map_err(|err| CoreError::MediaControls(format!("{err:?}")))
}

fn format_cover_url(path: &Path) -> Option<String> {
    let raw = path.to_str()?;
    #[cfg(target_os = "windows")]
    let normalized = raw.replace('/', "\\");
    #[cfg(not(target_os = "windows"))]
    let normalized = raw;
    Some(format!("file://{normalized}"))
}

fn map_event(event: &MediaControlEvent) -> Option<MediaCommand> {
    match event {
        MediaControlEvent::Play => Some(MediaCommand::Play),
        MediaControlEvent::Pause => Some(MediaCommand::Pause),
        MediaControlEvent::Toggle => Some(MediaCommand::Toggle),
        MediaControlEvent::Next => Some(MediaCommand::Next),
        MediaControlEvent::Previous => Some(MediaCommand::Previous),
        MediaControlEvent::Stop => Some(MediaCommand::Stop),
        MediaControlEvent::SetPosition(MediaPosition(pos)) => Some(MediaCommand::Seek {
            position_ms: u64::try_from(pos.as_millis()).unwrap_or(u64::MAX),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;

    #[test]
    fn desktop_media_controls_handles_updates_without_panicking() -> Result<(), CoreError> {
        let controls = DesktopMediaControls::new();
        controls.set_command_sink(Arc::new(|_| {}));
        let meta = MediaMetadata {
            title: "Instant Crush".to_owned(),
            artist: "Daft Punk".to_owned(),
            album: Some("Random Access Memories".to_owned()),
            duration_ms: Some(337_000),
            cover_path: None,
        };
        controls.set_metadata(Some(&meta))?;
        controls.set_playback(MediaPlaybackState::Playing {
            position_ms: 12_000,
        })?;
        controls.set_playback(MediaPlaybackState::Stopped)?;
        controls.set_metadata(None)?;
        controls.detach_hwnd();
        Ok(())
    }

    #[test]
    fn format_cover_url_uses_file_scheme() {
        let path = PathBuf::from("/tmp/cover.jpg");
        let formatted = format_cover_url(&path);
        #[cfg(target_os = "windows")]
        assert_eq!(formatted.as_deref(), Some("file://\\tmp\\cover.jpg"));
        #[cfg(not(target_os = "windows"))]
        assert_eq!(formatted.as_deref(), Some("file:///tmp/cover.jpg"));
    }
}
