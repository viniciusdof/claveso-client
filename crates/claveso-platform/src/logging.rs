//! Optional diagnostic logging to a file under the platform state directory.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use claveso_core::{ClientFlavor, CoreError, UserSettings};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::PlatformPaths;

/// Environment variable holding the log filter directives.
pub const LOG_ENV: &str = "CLAVESO_LOG";

/// Installs file logging when `CLAVESO_LOG` or the shared `config.toml` sets a filter.
///
/// The log is append-only and never rotated, so it grows until it is deleted by hand.
///
/// # Errors
///
/// Returns [`CoreError::Storage`] when the log directory or file cannot be created, or when a
/// global subscriber is already installed.
pub fn init_file_logging(flavor: ClientFlavor) -> Result<(), CoreError> {
    let paths = PlatformPaths::resolve();
    let env = std::env::var(LOG_ENV).ok();
    let config_filter = UserSettings::load(&paths.config_file())
        .ok()
        .flatten()
        .and_then(|settings| settings.log_filter().map(str::to_owned));
    init(
        &paths.state_dir,
        flavor,
        resolve_filter(env.as_deref(), config_filter.as_deref()).as_deref(),
    )
}

fn resolve_filter(env: Option<&str>, config: Option<&str>) -> Option<String> {
    let chosen = env
        .filter(|value| !value.trim().is_empty())
        .or_else(|| config.filter(|value| !value.trim().is_empty()))?;
    Some(chosen.to_owned())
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
    let filter = EnvFilter::try_new(directives)
        .map_err(|err| CoreError::InvalidConfig(format!("invalid log filter: {err}")))?;
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(filter)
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
    fn resolve_filter_prefers_env_then_config() {
        assert_eq!(
            resolve_filter(Some("debug"), Some("info")),
            Some("debug".to_owned())
        );
        assert_eq!(
            resolve_filter(Some("  "), Some("info")),
            Some("info".to_owned())
        );
        assert_eq!(resolve_filter(None, Some("warn")), Some("warn".to_owned()));
        assert_eq!(resolve_filter(Some(""), Some("  ")), None);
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
