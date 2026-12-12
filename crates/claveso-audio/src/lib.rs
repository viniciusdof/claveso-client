//! Rust audio playback backend implementing [`claveso_core::AudioBackend`].

mod controller;
mod decode;
mod device;
mod output;
mod resample;
mod segments;
mod stream;
#[cfg(test)]
mod tests;
mod track;
mod worker;

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use claveso_core::UserSettings;

use controller::{Controls, EngineCommand};
use device::CpalOutputFactory;
use output::DEFAULT_BUFFER_MS;
#[cfg(test)]
use output::OutputFactory;
use stream::{DEFAULT_READAHEAD_BYTES, StreamConfig};

/// Buffering choices for [`AudioEngine::with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioOptions {
    /// Output buffer length in milliseconds.
    pub buffer_ms: u32,
    /// Bytes of a stream downloaded ahead of the playback position.
    pub readahead_bytes: usize,
}

impl Default for AudioOptions {
    fn default() -> Self {
        Self {
            buffer_ms: DEFAULT_BUFFER_MS,
            readahead_bytes: DEFAULT_READAHEAD_BYTES,
        }
    }
}

impl AudioOptions {
    /// Reads the `[audio]` buffering keys from `config.toml` settings.
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        Self {
            buffer_ms: settings.buffer_ms(),
            readahead_bytes: settings.readahead_bytes(),
        }
    }
}

/// Audio playback engine backed by Symphonia, pure-Rust Opus, and lock-free `cpal` output.
pub struct AudioEngine {
    tx: Sender<EngineCommand>,
    controls: Arc<Controls>,
    worker: Option<JoinHandle<()>>,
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
        Self::with_options(AudioOptions::default())
    }

    /// Creates an idle [`AudioEngine`] with the given buffering.
    #[must_use]
    pub fn with_options(options: AudioOptions) -> Self {
        Self::spawn(
            Arc::new(CpalOutputFactory {
                buffer_ms: options.buffer_ms,
            }),
            StreamConfig {
                readahead: options.readahead_bytes,
                ring: options.readahead_bytes,
                ..StreamConfig::default()
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn with_output_factory(output_factory: Arc<dyn OutputFactory>) -> Self {
        Self::spawn(output_factory, StreamConfig::default())
    }

    #[cfg(test)]
    pub(crate) fn with_output_factory_and_stream_config(
        output_factory: Arc<dyn OutputFactory>,
        stream_config: StreamConfig,
    ) -> Self {
        Self::spawn(output_factory, stream_config)
    }
}
