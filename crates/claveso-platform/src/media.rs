//! Desktop OS media controls bridge (MPRIS / macOS Now Playing / Windows SMTC).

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

/// Desktop [`MediaControls`] backed by `souvlaki`, degrading cleanly when unavailable.
pub struct DesktopMediaControls {
    inner: Mutex<Option<OsMediaControls>>,
}

impl std::fmt::Debug for DesktopMediaControls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let active = self.inner.lock().is_ok_and(|guard| guard.is_some());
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
        let config = PlatformConfig {
            dbus_name: "org.claveso.client",
            display_name: "Claveso",
            hwnd: None,
        };
        let inner = match OsMediaControls::new(config) {
            Ok(controls) => Some(controls),
            Err(err) => {
                debug!(
                    ?err,
                    "OS media controls unavailable; running without bridge"
                );
                None
            }
        };
        Self {
            inner: Mutex::new(inner),
        }
    }
}

impl MediaControls for DesktopMediaControls {
    fn set_command_sink(&self, sink: MediaCommandSink) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let Some(controls) = guard.as_mut() else {
            return;
        };
        if let Err(err) = controls.attach(move |event| {
            if let Some(command) = map_event(&event) {
                sink(command);
            }
        }) {
            debug!(?err, "failed to attach OS media controls callback");
        }
    }

    fn set_metadata(&self, metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| CoreError::MediaControls("media controls lock poisoned".to_owned()))?;
        let Some(controls) = guard.as_mut() else {
            return Ok(());
        };
        let cover_url = metadata
            .and_then(|m| m.cover_path.as_ref())
            .and_then(|path| path.to_str())
            .map(|path| format!("file://{path}"));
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

    fn set_playback(&self, state: MediaPlaybackState) -> Result<(), CoreError> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| CoreError::MediaControls("media controls lock poisoned".to_owned()))?;
        let Some(controls) = guard.as_mut() else {
            return Ok(());
        };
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
