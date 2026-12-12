//! Optional diagnostic logging to daily files under the platform state directory.

use std::path::Path;

use claveso_core::{ClientFlavor, CoreError, UserSettings};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::PlatformPaths;

/// Environment variable holding the log filter directives.
pub const LOG_ENV: &str = "CLAVESO_LOG";

/// Installs file logging when `CLAVESO_LOG` or the shared `config.toml` sets a filter.
///
/// Logs go to `claveso-<flavor>.YYYY-MM-DD.log`, one file per UTC day, keeping today's file plus
/// the `logging.max_days` previous ones.
///
/// # Errors
///
/// Returns [`CoreError::Storage`] when the OS directories cannot be resolved, the log directory or
/// file cannot be created, or a global subscriber is already installed.
pub fn init_file_logging(flavor: ClientFlavor) -> Result<(), CoreError> {
    let paths = PlatformPaths::resolve()?;
    let env = std::env::var(LOG_ENV).ok();
    let settings = UserSettings::load(&paths.config_file())
        .ok()
        .flatten()
        .unwrap_or_default();
    init(
        &paths.state_dir,
        flavor,
        resolve_filter(env.as_deref(), settings.log_filter()).as_deref(),
        settings.log_max_days(),
    )
}

fn resolve_filter(env: Option<&str>, config: Option<&str>) -> Option<String> {
    let chosen = env
        .filter(|value| !value.trim().is_empty())
        .or_else(|| config.filter(|value| !value.trim().is_empty()))?;
    Some(chosen.to_owned())
}

fn init(
    dir: &Path,
    flavor: ClientFlavor,
    directives: Option<&str>,
    max_days: u16,
) -> Result<(), CoreError> {
    let Some(subscriber) = build_subscriber(dir, flavor, directives, max_days)? else {
        return Ok(());
    };
    subscriber
        .try_init()
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    tracing::info!(pid = std::process::id(), dir = %dir.display(), "file logging enabled");
    Ok(())
}

fn build_subscriber(
    dir: &Path,
    flavor: ClientFlavor,
    directives: Option<&str>,
    max_days: u16,
) -> Result<Option<impl tracing::Subscriber + Send + Sync>, CoreError> {
    let Some(directives) = directives.filter(|value| !value.trim().is_empty()) else {
        return Ok(None);
    };
    let filter = EnvFilter::try_new(directives)
        .map_err(|err| CoreError::InvalidConfig(format!("invalid log filter: {err}")))?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(format!("claveso-{}", flavor.as_key()))
        .filename_suffix("log")
        .max_log_files(usize::from(max_days) + 1)
        .build(dir)
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(appender)
        .finish();
    Ok(Some(subscriber))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use claveso_core::{ClientFlavor, CoreError};

    use super::*;

    fn log_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("claveso-logging-{name}-{}", std::process::id()))
    }

    fn log_files(dir: &Path) -> Result<Vec<PathBuf>, CoreError> {
        let mut files = std::fs::read_dir(dir)
            .map_err(|err| CoreError::Storage(err.to_string()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        files.sort();
        Ok(files)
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
            init(&dir, ClientFlavor::Tui, directives, 7)?;
            assert!(!dir.exists(), "{name} directives created {}", dir.display());
        }
        Ok(())
    }

    #[test]
    fn installed_subscriber_writes_a_dated_flavor_log() -> Result<(), CoreError> {
        let dir = log_dir("enabled");
        let Some(subscriber) = build_subscriber(&dir, ClientFlavor::Desktop, Some("info"), 7)?
        else {
            return Err(CoreError::Storage("expected logging subscriber".to_owned()));
        };

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("logging marker");
        });

        let files = log_files(&dir)?;
        let [path] = files.as_slice() else {
            return Err(CoreError::Storage(format!(
                "expected one log file: {files:?}"
            )));
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        assert!(name.starts_with("claveso-desktop."), "{name}");
        assert!(path.extension().is_some_and(|ext| ext == "log"), "{name}");
        let text =
            std::fs::read_to_string(path).map_err(|err| CoreError::Storage(err.to_string()))?;
        assert!(text.contains("logging marker"));

        std::fs::remove_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(())
    }

    #[test]
    fn restarting_keeps_todays_log_with_one_day_retention() -> Result<(), CoreError> {
        let dir = log_dir("restart");
        for marker in ["before restart", "after restart"] {
            let Some(subscriber) = build_subscriber(&dir, ClientFlavor::Tui, Some("info"), 1)?
            else {
                return Err(CoreError::Storage("expected logging subscriber".to_owned()));
            };
            tracing::subscriber::with_default(subscriber, || tracing::warn!("{marker}"));
        }

        let files = log_files(&dir)?;
        let [path] = files.as_slice() else {
            return Err(CoreError::Storage(format!(
                "expected one log file: {files:?}"
            )));
        };
        let text =
            std::fs::read_to_string(path).map_err(|err| CoreError::Storage(err.to_string()))?;
        assert!(text.contains("before restart"), "{text}");
        assert!(text.contains("after restart"), "{text}");

        std::fs::remove_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(())
    }

    #[test]
    fn old_daily_logs_beyond_max_days_are_pruned() -> Result<(), CoreError> {
        let dir = log_dir("pruned");
        std::fs::create_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        for day in 1..=4 {
            std::fs::write(dir.join(format!("claveso-tui.2020-01-0{day}.log")), b"old")
                .map_err(|err| CoreError::Storage(err.to_string()))?;
        }
        std::fs::write(dir.join("unrelated.txt"), b"keep")
            .map_err(|err| CoreError::Storage(err.to_string()))?;

        let Some(subscriber) = build_subscriber(&dir, ClientFlavor::Tui, Some("info"), 2)? else {
            return Err(CoreError::Storage("expected logging subscriber".to_owned()));
        };
        tracing::subscriber::with_default(subscriber, || tracing::warn!("fresh"));

        let files = log_files(&dir)?;
        let logs = files
            .iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "log"))
            .count();
        assert!(logs <= 3, "kept {files:?}");
        assert!(dir.join("unrelated.txt").exists());

        std::fs::remove_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        Ok(())
    }
}
