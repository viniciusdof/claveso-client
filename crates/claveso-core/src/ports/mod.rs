//! Swappable platform port traits and default no-op / in-memory adapters.

mod audio;
mod gateway;
mod media;
mod secrets;

use std::sync::Arc;

pub use self::audio::{
    AudioBackend, AudioEvent, AudioEventSink, AudioSource, AudioStreamReader, NoopAudioBackend,
    OutputDevice, OutputKind,
};
pub use self::gateway::{CoverPayload, GatewayConnect, GatewayFactory, ServerGateway};
pub use self::media::{
    MediaCommand, MediaCommandSink, MediaControls, MediaMetadata, MediaPlaybackState,
    NoopMediaControls,
};
pub use self::secrets::{InMemorySecretStore, SecretKey, SecretStore};

/// Callback invoked whenever `claveso-core` publishes a new snapshot or event.
pub type WakeupCallback = Arc<dyn Fn() + Send + Sync>;

/// Platform adapters injected into [`crate::Core::start`].
pub struct PlatformAdapters {
    /// Audio playback implementation.
    pub audio: Arc<dyn AudioBackend>,
    /// Per-client credential store.
    pub secrets: Arc<dyn SecretStore>,
    /// OS media controls bridge.
    pub media_controls: Arc<dyn MediaControls>,
    /// Factory creating [`ServerGateway`] connections per server profile.
    pub gateway_factory: Arc<dyn GatewayFactory>,
    /// Optional UI wakeup hook invoked on state/event updates.
    pub on_wake: Option<WakeupCallback>,
}

impl PlatformAdapters {
    /// Starts building [`PlatformAdapters`] with no-op / in-memory defaults.
    #[must_use]
    pub fn builder() -> PlatformAdaptersBuilder {
        PlatformAdaptersBuilder::default()
    }
}

impl Default for PlatformAdapters {
    fn default() -> Self {
        Self::builder().build()
    }
}

impl std::fmt::Debug for PlatformAdapters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformAdapters")
            .field("has_on_wake", &self.on_wake.is_some())
            .finish_non_exhaustive()
    }
}

/// Builder for [`PlatformAdapters`].
pub struct PlatformAdaptersBuilder {
    audio: Arc<dyn AudioBackend>,
    secrets: Arc<dyn SecretStore>,
    media_controls: Arc<dyn MediaControls>,
    gateway_factory: Arc<dyn GatewayFactory>,
    on_wake: Option<WakeupCallback>,
}

impl Default for PlatformAdaptersBuilder {
    fn default() -> Self {
        Self {
            audio: Arc::new(NoopAudioBackend),
            secrets: Arc::new(InMemorySecretStore::default()),
            media_controls: Arc::new(NoopMediaControls),
            gateway_factory: Arc::new(crate::gateway::SdkGatewayFactory),
            on_wake: None,
        }
    }
}

impl PlatformAdaptersBuilder {
    /// Sets the [`AudioBackend`] implementation.
    #[must_use]
    pub fn audio(mut self, audio: Arc<dyn AudioBackend>) -> Self {
        self.audio = audio;
        self
    }

    /// Sets the [`SecretStore`] implementation.
    #[must_use]
    pub fn secrets(mut self, secrets: Arc<dyn SecretStore>) -> Self {
        self.secrets = secrets;
        self
    }

    /// Sets the [`MediaControls`] implementation.
    #[must_use]
    pub fn media_controls(mut self, media_controls: Arc<dyn MediaControls>) -> Self {
        self.media_controls = media_controls;
        self
    }

    /// Sets the [`GatewayFactory`] used to build server gateways (e.g. fakes in tests).
    #[must_use]
    pub fn gateway_factory(mut self, gateway_factory: Arc<dyn GatewayFactory>) -> Self {
        self.gateway_factory = gateway_factory;
        self
    }

    /// Sets an optional UI wakeup callback invoked after snapshot or event updates.
    #[must_use]
    pub fn on_wake(mut self, callback: WakeupCallback) -> Self {
        self.on_wake = Some(callback);
        self
    }

    /// Builds [`PlatformAdapters`].
    #[must_use]
    pub fn build(self) -> PlatformAdapters {
        PlatformAdapters {
            audio: self.audio,
            secrets: self.secrets,
            media_controls: self.media_controls,
            gateway_factory: self.gateway_factory,
            on_wake: self.on_wake,
        }
    }
}
