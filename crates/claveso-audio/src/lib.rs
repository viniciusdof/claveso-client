//! Rust audio playback backend implementing [`claveso_core::AudioBackend`].

mod decode;
mod engine;
mod output;
mod resample;
mod stream;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use claveso_core::protocol::Id;
use claveso_core::{AudioBackend, AudioEventSink, AudioSource, CoreError};
use tracing::debug;

use engine::{EngineCommand, EngineController};
use output::{CpalOutputFactory, OutputFactory};
#[cfg(test)]
use stream::StreamConfig;

/// Audio playback engine backed by Symphonia, pure-Rust Opus, and lock-free `cpal` output.
pub struct AudioEngine {
    controller: EngineController,
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine").finish_non_exhaustive()
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    /// Creates an idle [`AudioEngine`] instance without opening audio hardware until playback starts.
    #[must_use]
    pub fn new() -> Self {
        Self::with_output_factory(Arc::new(CpalOutputFactory))
    }

    pub(crate) fn with_output_factory(output_factory: Arc<dyn OutputFactory>) -> Self {
        Self {
            controller: EngineController::spawn(output_factory),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_output_factory_and_stream_config(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
    ) -> Self {
        Self {
            controller: EngineController::spawn_with_config(output_factory, stream_config),
        }
    }
}

impl AudioBackend for AudioEngine {
    fn set_event_sink(&self, sink: AudioEventSink) {
        self.controller.set_event_sink(sink);
    }

    fn load(&self, source: AudioSource) -> Result<(), CoreError> {
        debug!(track_id = %source.track_id, start_ms = source.start_ms, "audio load requested");
        self.controller.load(source)
    }

    fn adopt(&self, track_id: Id) -> bool {
        let adopted = self.controller.adopt(track_id);
        debug!(%track_id, adopted, "audio adopt requested");
        adopted
    }

    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError> {
        debug!(track_id = %source.track_id, "audio prefetch requested");
        self.controller.send(EngineCommand::Prefetch(source))
    }

    fn pause(&self) -> Result<(), CoreError> {
        debug!("audio pause requested");
        self.controller.set_paused(true)
    }

    fn resume(&self) -> Result<(), CoreError> {
        debug!("audio resume requested");
        self.controller.set_paused(false)
    }

    fn seek(&self, track_id: Id, position_ms: u64) -> Result<(), CoreError> {
        debug!(%track_id, position_ms, "audio seek requested");
        self.controller
            .send(EngineCommand::Seek(track_id, position_ms))
    }

    fn set_volume(&self, volume: u8) -> Result<(), CoreError> {
        debug!(volume, "audio volume updated");
        self.controller.set_volume(volume);
        Ok(())
    }

    fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError> {
        debug!(%track_id, gain, "audio ReplayGain multiplier updated");
        self.controller.set_gain_linear(track_id, gain)
    }

    fn stop(&self) -> Result<(), CoreError> {
        debug!("audio stop requested");
        self.controller.stop()
    }
}
