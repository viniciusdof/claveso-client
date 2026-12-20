use std::sync::Arc;

use bytes::Bytes;
use claveso_sdk::protocol::Id;

use crate::CoreError;

/// Callback delivering events from an [`AudioBackend`] back into `claveso-core`.
pub type AudioEventSink = Arc<dyn Fn(AudioEvent) + Send + Sync>;

/// Hook a backend calls to tear down a stream transport the listener abandoned.
pub type StreamCancelHook = Arc<dyn Fn() + Send + Sync>;

/// Byte-chunk reader decoupling [`AudioBackend`] implementations from `claveso-sdk`.
pub trait AudioStreamReader: Send {
    /// Pulls the next chunk of audio bytes; returns `Ok(None)` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] or [`CoreError::Disconnected`] if reading fails.
    fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError>;

    /// Returns a hook that closes the transport so a stalled read ends promptly.
    fn cancel_hook(&self) -> Option<StreamCancelHook> {
        None
    }
}

/// Stream descriptor and metadata passed to [`AudioBackend::load`] or [`AudioBackend::prefetch`].
pub struct AudioSource {
    /// Track identifier being streamed.
    pub track_id: Id,
    /// MIME content type, such as `audio/flac` or `audio/ogg; codecs=opus`.
    pub content_type: Option<String>,
    /// Total remaining byte length when known.
    pub content_length: Option<u64>,
    /// Starting timestamp offset in milliseconds (non-zero for live transcode seeks).
    pub start_ms: u64,
    /// Whether this stream is a server transcode (explicit or negotiated).
    pub transcoded: bool,
    /// Peak-limited `ReplayGain` multiplier applied to this track only.
    pub gain_linear: f32,
    /// Progressive byte-chunk reader.
    pub reader: Box<dyn AudioStreamReader>,
}

impl std::fmt::Debug for AudioSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioSource")
            .field("track_id", &self.track_id)
            .field("content_type", &self.content_type)
            .field("content_length", &self.content_length)
            .field("start_ms", &self.start_ms)
            .field("transcoded", &self.transcoded)
            .field("gain_linear", &self.gain_linear)
            .finish_non_exhaustive()
    }
}

/// What kind of hardware an output device is, for picking an icon or label.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OutputKind {
    /// Built-in or external speakers.
    Speakers,
    /// Headphones or a headset.
    Headphones,
    /// A Bluetooth device that is not headphones.
    Bluetooth,
    /// Audio through an HDMI or `DisplayPort` display.
    Display,
    /// A USB, Thunderbolt, or `FireWire` DAC or interface.
    Usb,
    /// A network target such as `AirPlay`.
    Network,
    /// A virtual, loopback, or aggregate device.
    Virtual,
    /// The backend could not tell.
    #[default]
    Other,
}

/// A local output device a backend can play to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDevice {
    /// Stable identifier used to select and persist the device.
    pub id: String,
    /// Human-readable name; several devices may share one.
    pub name: String,
    /// Hardware kind.
    pub kind: OutputKind,
    /// Whether this is the OS default device right now.
    pub is_default: bool,
}

/// Playback lifecycle event emitted by an [`AudioBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioEvent {
    /// Current decoded playback position in milliseconds.
    Position {
        /// Track identifier.
        track_id: Id,
        /// Elapsed playback time in milliseconds.
        position_ms: u64,
    },
    /// Buffering state transition.
    Buffering {
        /// Track identifier.
        track_id: Id,
        /// Whether the output is waiting for stream data.
        buffering: bool,
    },
    /// Track finished decoding and draining to output.
    TrackEnded {
        /// Track identifier that ended.
        track_id: Id,
    },
    /// The playing track can no longer be sought locally and must be loaded again at `position_ms`.
    ReloadRequired {
        /// Track identifier to reload.
        track_id: Id,
        /// Target playback position in milliseconds.
        position_ms: u64,
    },
    /// Unrecoverable audio pipeline error.
    Error {
        /// Track identifier affected.
        track_id: Id,
        /// Human-readable reason.
        message: String,
    },
}

/// Swappable audio rendering backend controlled by `claveso-core`.
pub trait AudioBackend: Send + Sync {
    /// Registers the sink receiving playback events.
    fn set_event_sink(&self, sink: AudioEventSink);

    /// Loads and begins playing `source`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] if the backend cannot start playback.
    fn load(&self, source: AudioSource) -> Result<(), CoreError>;

    /// Takes over the prefetched `track_id` once it plays gaplessly; `false` means load it instead.
    fn adopt(&self, track_id: Id) -> bool;

    /// Prefetches the next track for gapless transition.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] if prefetching fails.
    fn prefetch(&self, source: AudioSource) -> Result<(), CoreError>;

    /// Pauses output without dropping the active stream.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn pause(&self) -> Result<(), CoreError>;

    /// Resumes paused output.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn resume(&self) -> Result<(), CoreError>;

    /// Seeks `track_id` when it is the track being heard; other ids are ignored.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] if local seeking fails.
    fn seek(&self, track_id: Id, position_ms: u64) -> Result<(), CoreError>;

    /// Sets user volume as a percentage from 0 to 100.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn set_volume(&self, volume: u8) -> Result<(), CoreError>;

    /// Replaces the peak-limited `ReplayGain` multiplier of `track_id` if it is playing or prefetched.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn set_gain_linear(&self, track_id: Id, gain: f32) -> Result<(), CoreError>;

    /// Stops output and drops any active or prefetched streams.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn stop(&self) -> Result<(), CoreError>;

    /// Lists the output devices this backend can play to.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] when the devices cannot be enumerated.
    fn output_devices(&self) -> Result<Vec<OutputDevice>, CoreError>;

    /// Moves playback to the device with this id, or to the OS default for `None`, keeping the position.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Audio`] on backend failure.
    fn set_output_device(&self, device: Option<String>) -> Result<(), CoreError>;
}

/// No-op [`AudioBackend`] for `--remote` mode and headless tests.
#[derive(Debug, Default)]
pub struct NoopAudioBackend;

impl AudioBackend for NoopAudioBackend {
    fn set_event_sink(&self, _sink: AudioEventSink) {}

    fn load(&self, _source: AudioSource) -> Result<(), CoreError> {
        Ok(())
    }

    fn adopt(&self, _track_id: Id) -> bool {
        false
    }

    fn prefetch(&self, _source: AudioSource) -> Result<(), CoreError> {
        Ok(())
    }

    fn pause(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn resume(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn seek(&self, _track_id: Id, _position_ms: u64) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_volume(&self, _volume: u8) -> Result<(), CoreError> {
        Ok(())
    }

    fn set_gain_linear(&self, _track_id: Id, _gain: f32) -> Result<(), CoreError> {
        Ok(())
    }

    fn stop(&self) -> Result<(), CoreError> {
        Ok(())
    }

    fn output_devices(&self) -> Result<Vec<OutputDevice>, CoreError> {
        Ok(Vec::new())
    }

    fn set_output_device(&self, _device: Option<String>) -> Result<(), CoreError> {
        Ok(())
    }
}
