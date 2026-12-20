//! Error types for `claveso-core`.

use std::time::Duration;

use thiserror::Error;

use crate::i18n::Locale;

/// Error returned or emitted by `claveso-core`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CoreError {
    /// Invalid configuration or input parameter.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// Failed to start the internal async runtime.
    #[error("failed to initialize runtime: {0}")]
    RuntimeInit(String),

    /// Core actor stopped or is no longer accepting commands.
    #[error("core is shut down")]
    Shutdown,

    /// Command queue is full; caller should retry after the actor catches up.
    #[error("command queue is full")]
    Overloaded,

    /// Operation requires an authenticated session.
    #[error("authentication required")]
    AuthRequired,

    /// Remote session or server is unreachable.
    #[error("disconnected: {0}")]
    Disconnected(String),

    /// Requested resource was not found on the server.
    #[error("not found: {0}")]
    NotFound(String),

    /// Server rejected input.
    #[error("validation error: {0}")]
    Validation(String),

    /// Sign-in form is missing the server URL, username, or password.
    #[error("server URL, username, and password are required")]
    SignInIncomplete,

    /// Playlist entry points at a track the server no longer has.
    #[error("playlist entry is unavailable")]
    EntryUnavailable,

    /// Resource changed elsewhere since it was loaded (HTTP 409).
    #[error("changed elsewhere; reloaded the latest version")]
    Conflict,

    /// Playlist is synced read-only from a library file.
    #[error("this playlist is synced from a library file and is read-only")]
    PlaylistReadOnly,

    /// Selected transcode profile is no longer offered by the server.
    #[error("transcode profile \"{profile}\" is no longer offered; using Original")]
    ProfileUnavailable {
        /// Profile identifier the server rejected.
        profile: String,
    },

    /// No compatible direct format or transcode profile is available for the track.
    #[error("no compatible audio format is available for this track")]
    NoCompatibleFormat,

    /// Automatic streaming quality requires server transcoding support.
    #[error("automatic audio quality is not offered by the server")]
    AutoUnavailable,

    /// Platform integration failed.
    #[error("platform error: {0}")]
    Platform(String),

    /// Autoplay requires this device to join Connect first.
    #[error("join Connect before requesting autoplay")]
    NotConnected,

    /// The Connect queue cannot hold more tracks.
    #[error("the queue is full")]
    QueueFull,

    /// The caller's role in the session cannot change the queue.
    #[error("your role in this session cannot change the queue")]
    QueueForbidden,

    /// Server rate-limited the client.
    #[error("rate limited")]
    RateLimited {
        /// Suggested wait before retrying.
        retry_after: Option<Duration>,
    },

    /// Unexpected server or transport failure.
    #[error("server error: {0}")]
    Server(String),

    /// Audio backend failure.
    #[error("audio error: {0}")]
    Audio(String),

    /// Secret storage failure.
    #[error("secret store error: {0}")]
    SecretStore(String),

    /// OS media controls failure.
    #[error("media controls error: {0}")]
    MediaControls(String),

    /// Local storage or cache failure.
    #[error("storage error: {0}")]
    Storage(String),
}

impl CoreError {
    /// Returns the message to show the user in `locale`; server and OS details stay as received.
    #[must_use]
    pub fn message(&self, locale: Locale) -> String {
        let (key, detail) = match self {
            Self::InvalidConfig(detail) => ("error.invalid_config", Some(detail)),
            Self::RuntimeInit(detail) => ("error.runtime_init", Some(detail)),
            Self::Shutdown => ("error.shutdown", None),
            Self::Overloaded => ("error.overloaded", None),
            Self::AuthRequired => ("error.auth_required", None),
            Self::Disconnected(detail) => ("error.disconnected", Some(detail)),
            Self::NotFound(detail) => ("error.not_found", Some(detail)),
            Self::Validation(detail) => ("error.validation", Some(detail)),
            Self::SignInIncomplete => ("error.sign_in_incomplete", None),
            Self::EntryUnavailable => ("error.entry_unavailable", None),
            Self::Conflict => ("error.conflict", None),
            Self::PlaylistReadOnly => ("error.playlist_read_only", None),
            Self::ProfileUnavailable { profile } => ("error.profile_unavailable", Some(profile)),
            Self::NoCompatibleFormat => ("error.no_compatible_format", None),
            Self::AutoUnavailable => ("error.auto_unavailable", None),
            Self::Platform(detail) => ("error.platform", Some(detail)),
            Self::NotConnected => ("error.not_connected", None),
            Self::QueueFull => ("error.queue_full", None),
            Self::QueueForbidden => ("error.queue_forbidden", None),
            Self::RateLimited { .. } => ("error.rate_limited", None),
            Self::Server(detail) => ("error.server", Some(detail)),
            Self::Audio(detail) => ("error.audio", Some(detail)),
            Self::SecretStore(detail) => ("error.secret_store", Some(detail)),
            Self::MediaControls(detail) => ("error.media_controls", Some(detail)),
            Self::Storage(detail) => ("error.storage", Some(detail)),
        };
        let text = locale.t(key);
        match detail {
            Some(detail) => text.arg("detail", detail).into(),
            None => text.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_translate_the_kind_and_keep_the_detail() {
        let error = CoreError::Server("upstream timeout".to_owned());
        assert_eq!(error.message(Locale::En), error.to_string());
        let translated = error.message(Locale::PtBr);
        assert!(translated.ends_with(": upstream timeout"), "{translated}");
        assert_ne!(translated, error.to_string());
        let detail = || "detail".to_owned();
        for error in [
            CoreError::InvalidConfig(detail()),
            CoreError::RuntimeInit(detail()),
            CoreError::Shutdown,
            CoreError::Overloaded,
            CoreError::AuthRequired,
            CoreError::Disconnected(detail()),
            CoreError::NotFound(detail()),
            CoreError::Validation(detail()),
            CoreError::SignInIncomplete,
            CoreError::EntryUnavailable,
            CoreError::Conflict,
            CoreError::PlaylistReadOnly,
            CoreError::ProfileUnavailable { profile: detail() },
            CoreError::NoCompatibleFormat,
            CoreError::AutoUnavailable,
            CoreError::Platform(detail()),
            CoreError::NotConnected,
            CoreError::QueueFull,
            CoreError::QueueForbidden,
            CoreError::RateLimited { retry_after: None },
            CoreError::Server(detail()),
            CoreError::Audio(detail()),
            CoreError::SecretStore(detail()),
            CoreError::MediaControls(detail()),
            CoreError::Storage(detail()),
        ] {
            assert_eq!(error.message(Locale::En), error.to_string());
            assert!(!error.message(Locale::PtBr).starts_with("error."));
        }
    }
}
