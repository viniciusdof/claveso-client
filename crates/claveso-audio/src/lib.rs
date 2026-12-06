//! Rust audio playback backend implementing [`claveso_core::AudioBackend`].

use std::sync::Mutex;

use claveso_core::{AudioBackend, AudioEventSink, AudioSource, CoreError};
use tracing::debug;

/// Audio engine backed by `symphonia` + `cpal` (wired in Milestone 3).
#[derive(Default)]
pub struct AudioEngine {
    sink: Mutex<Option<AudioEventSink>>,
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine").finish_non_exhaustive()
    }
}

impl AudioEngine {
    /// Creates an idle [`AudioEngine`] instance without opening audio hardware.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioBackend for AudioEngine {
    fn set_event_sink(&self, sink: AudioEventSink) {
        if let Ok(mut guard) = self.sink.lock() {
            *guard = Some(sink);
        }
    }

    fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        debug!(track_id = %source.track_id, start_ms = source.start_ms, "audio load requested");
        Ok(())
    }

    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError> {
        debug!(track_id = %source.track_id, "audio prefetch requested");
        Ok(())
    }

    fn pause(&self) -> Result<(), CoreError> {
        debug!("audio pause requested");
        Ok(())
    }

    fn resume(&self) -> Result<(), CoreError> {
        debug!("audio resume requested");
        Ok(())
    }

    fn seek(&self, position_ms: u64) -> Result<(), CoreError> {
        debug!(position_ms, "audio seek requested");
        Ok(())
    }

    fn set_volume(&self, volume: u8) -> Result<(), CoreError> {
        debug!(volume, "audio volume updated");
        Ok(())
    }

    fn set_gain_linear(&self, gain: f32) -> Result<(), CoreError> {
        debug!(gain, "audio ReplayGain multiplier updated");
        Ok(())
    }

    fn stop(&self) -> Result<(), CoreError> {
        debug!("audio stop requested");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_engine_constructs_and_stops_cleanly() -> Result<(), CoreError> {
        let engine = AudioEngine::new();
        engine.set_volume(80)?;
        engine.set_gain_linear(1.0)?;
        engine.stop()?;
        Ok(())
    }
}
