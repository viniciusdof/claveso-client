//! Optional diagnostic logging to a file under the platform state directory.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use claveso_core::{ClientFlavor, CoreError};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::PlatformPaths;

/// Environment variable holding the log filter directives.
pub const LOG_ENV: &str = "CLAVESO_LOG";

/// Installs file logging when [`LOG_ENV`] holds a non-empty filter.
///
/// The log is append-only and never rotated, so it grows until it is deleted by hand.
///
/// # Errors
///
/// Returns [`CoreError::Storage`] when the log directory or file cannot be created, or when a
/// global subscriber is already installed.
pub fn init_file_logging(flavor: ClientFlavor) -> Result<(), CoreError> {
    init(
        &PlatformPaths::resolve().state_dir,
        flavor,
        std::env::var(LOG_ENV).ok().as_deref(),
    )
}

fn init(dir: &Path, flavor: ClientFlavor, directives: Option<&str>) -> Result<(), CoreError> {
    let Some((subscriber, path)) = build_subscriber(dir, flavor, directives)? else {
        return Ok(());
    };
    subscriber
        .try_init()
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    tracing::info!(pid = std::process::id(), path = %path.display(), "file logging enabled");
    Ok(())
}

fn build_subscriber(
    dir: &Path,
    flavor: ClientFlavor,
    directives: Option<&str>,
) -> Result<Option<(impl tracing::Subscriber + Send + Sync, PathBuf)>, CoreError> {
    let Some(directives) = directives else {
        return Ok(None);
    };
    if directives.trim().is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(dir).map_err(|err| CoreError::Storage(err.to_string()))?;
    let path = dir.join(format!("claveso-{}.log", flavor.as_key()));
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(directives))
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .finish();
    Ok(Some((subscriber, path)))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use claveso_core::{ClientFlavor, CoreError};

    use super::*;

    fn log_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("claveso-logging-{name}-{}", std::process::id()))
    }

    #[test]
    fn missing_blank_or_spaced_directives_leave_logging_off() -> Result<(), CoreError> {
        for (name, directives) in [
            ("missing", None),
            ("blank", Some("")),
            ("spaced", Some("   ")),
        ] {
            let dir = log_dir(name);
            init(&dir, ClientFlavor::Tui, directives)?;
            assert!(!dir.exists(), "{name} directives created {}", dir.display());
        }
        Ok(())
    }

    #[test]
    fn installed_subscriber_appends_events_to_the_flavor_log() -> Result<(), CoreError> {
        let dir = log_dir("enabled");
        let Some((subscriber, path)) = build_subscriber(&dir, ClientFlavor::Desktop, Some("info"))?
        else {
            return Err(CoreError::Storage("expected logging subscriber".to_owned()));
        };

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("logging marker");
        });

        let text =
            std::fs::read_to_string(&path).map_err(|err| CoreError::Storage(err.to_string()))?;
        assert!(text.contains("logging marker"));

        std::fs::remove_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(())
    }
}
