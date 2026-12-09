//! Optional diagnostic logging to a file under the platform state directory.

use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Mutex;

use claveso_core::{ClientFlavor, CoreError};
use tracing_subscriber::EnvFilter;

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
    let Some(directives) = directives else {
        return Ok(());
    };
    if directives.trim().is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|err| CoreError::Storage(err.to_string()))?;
    let path = dir.join(format!("claveso-{}.log", flavor.as_key()));
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(directives))
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .try_init()
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    tracing::info!(pid = std::process::id(), path = %path.display(), "file logging enabled");
    Ok(())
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
        init(&dir, ClientFlavor::Desktop, Some("info"))?;

        tracing::warn!("logging marker");
        let text = std::fs::read_to_string(dir.join("claveso-desktop.log"))
            .map_err(|err| CoreError::Storage(err.to_string()))?;
        assert!(text.contains("file logging enabled"));
        assert!(text.contains("logging marker"));

        std::fs::remove_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(())
    }
}
