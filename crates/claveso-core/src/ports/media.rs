use std::path::PathBuf;
use std::sync::Arc;

use crate::CoreError;

/// Callback delivering OS media commands from [`MediaControls`] into `claveso-core`.
pub type MediaCommandSink = Arc<dyn Fn(MediaCommand) + Send + Sync>;

/// Command received from OS media keys or lock-screen controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    /// Resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Toggle play/pause.
    Toggle,
    /// Skip to next track.
    Next,
    /// Go to previous track.
    Previous,
    /// Stop playback.
    Stop,
    /// Seek to absolute position in milliseconds.
    Seek {
        /// Target position in milliseconds.
        position_ms: u64,
    },
}

/// Now-playing metadata published to OS media controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaMetadata {
    /// Track title.
    pub title: String,
    /// Formatted artist string.
    pub artist: String,
    /// Optional album title.
    pub album: Option<String>,
    /// Track duration in milliseconds.
    pub duration_ms: Option<u64>,
    /// Local path to cached album artwork.
    pub cover_path: Option<PathBuf>,
}

/// Playback state published to OS media controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPlaybackState {
    /// Nothing playing.
    Stopped,
    /// Playing at `position_ms`.
    Playing {
        /// Current position in milliseconds.
        position_ms: u64,
    },
    /// Paused at `position_ms`.
    Paused {
        /// Current position in milliseconds.
        position_ms: u64,
    },
}

/// OS media-controls bridge (MPRIS, macOS Now Playing, Windows SMTC, `MediaSession`).
pub trait MediaControls: Send + Sync {
    /// Registers the sink receiving commands from the OS.
    fn set_command_sink(&self, sink: MediaCommandSink);

    /// Updates now-playing metadata displayed by the OS.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::MediaControls`] if the OS bridge fails.
    fn set_metadata(&self, metadata: Option<&MediaMetadata>) -> Result<(), CoreError>;

    /// Updates playback state and progress displayed by the OS.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::MediaControls`] if the OS bridge fails.
    fn set_playback(&self, state: MediaPlaybackState) -> Result<(), CoreError>;
}

/// No-op [`MediaControls`] for headless tests or platforms without OS media integration.
#[derive(Debug, Default)]
pub struct NoopMediaControls;

impl MediaControls for NoopMediaControls {
    fn set_command_sink(&self, _sink: MediaCommandSink) {}

    fn set_metadata(&self, _metadata: Option<&MediaMetadata>) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_playback(&self, _state: MediaPlaybackState) -> Result<(), CoreError> {
        Ok(())
    }
}
