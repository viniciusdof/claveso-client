use std::process::{Command, Stdio};

use claveso_core::CoreError;

/// Opens an `http` or `https` URL in the system browser.
///
/// # Errors
///
/// Returns [`CoreError::InvalidConfig`] when `url` is not an HTTP(S) URL and
/// [`CoreError::Platform`] when the operating system launcher cannot be started.
pub fn open_browser(url: &str) -> Result<(), CoreError> {
    let mut command = browser_command(url)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| CoreError::Platform(err.to_string()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn browser_command(url: &str) -> Result<Command, CoreError> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(CoreError::InvalidConfig(
            "browser URL must start with http:// or https://".to_owned(),
        ));
    }
    let command = {
        #[cfg(target_os = "macos")]
        {
            let mut command = Command::new("open");
            command.arg(url);
            command
        }
        #[cfg(target_os = "windows")]
        {
            let mut command = Command::new("cmd");
            command.args(["/C", "start", "", url]);
            command
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let mut command = Command::new("xdg-open");
            command.arg(url);
            command
        }
    };
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_launcher_accepts_only_http_urls() {
        assert!(matches!(
            browser_command("file:///etc/passwd"),
            Err(CoreError::InvalidConfig(_))
        ));
        assert!(browser_command("https://music.example.com/account").is_ok());
    }

    #[test]
    fn browser_launcher_builds_the_platform_command() -> Result<(), CoreError> {
        const URL: &str = "https://music.example.com/account";
        let command = browser_command(URL)?;
        let args: Vec<&str> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap_or_default())
            .collect();
        #[cfg(target_os = "macos")]
        {
            assert_eq!(command.get_program(), "open");
            assert_eq!(args, [URL]);
        }
        #[cfg(target_os = "windows")]
        {
            assert_eq!(command.get_program(), "cmd");
            assert_eq!(args, ["/C", "start", "", URL]);
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            assert_eq!(command.get_program(), "xdg-open");
            assert_eq!(args, [URL]);
        }
        Ok(())
    }
}
