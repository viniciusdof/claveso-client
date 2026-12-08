//! Error types for `claveso-core`.

use std::time::Duration;

use thiserror::Error;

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

    /// Resource changed elsewhere since it was loaded (HTTP 409).
    #[error("changed elsewhere; reloaded the latest version")]
    Conflict,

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
