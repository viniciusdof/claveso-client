//! Token storage in the OS keyring or, when configured, an owner-only `0600` file.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use claveso_core::{CoreError, SecretKey, SecretStore};
use tracing::debug;

const KEYRING_SERVICE: &str = "claveso";

/// Owner-only (`0600`) file-backed [`SecretStore`].
pub struct FileSecretStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl std::fmt::Debug for FileSecretStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSecretStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl FileSecretStore {
    /// Creates a file-backed secret store targeting `path`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    fn read_map(&self) -> Result<BTreeMap<String, String>, CoreError> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        restrict_permissions(&self.path, 0o600);
        let raw = fs::read_to_string(&self.path).map_err(secret_err)?;
        if raw.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_str(&raw).map_err(secret_err)
    }

    fn write_map(&self, entries: &BTreeMap<String, String>) -> Result<(), CoreError> {
        if let Some(parent) = self.path.parent() {
            create_private_dir(parent)?;
        }
        let payload = serde_json::to_vec_pretty(entries).map_err(secret_err)?;
        let tmp_path = write_owner_only(&self.path, &payload)?;
        fs::rename(&tmp_path, &self.path).map_err(secret_err)
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::SecretStore("secret file lock poisoned".to_owned()))?;
        Ok(self.read_map()?.remove(&key.as_storage_id()))
    }

    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::SecretStore("secret file lock poisoned".to_owned()))?;
        let mut map = self.read_map()?;
        map.insert(key.as_storage_id(), token.to_owned());
        self.write_map(&map)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), CoreError> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::SecretStore("secret file lock poisoned".to_owned()))?;
        let mut map = self.read_map()?;
        if map.remove(&key.as_storage_id()).is_some() {
            self.write_map(&map)?;
        }
        Ok(())
    }
}

/// [`SecretStore`] backed by the OS keyring only; it fails instead of falling back to a file.
#[derive(Debug, Default)]
pub struct KeyringSecretStore;

impl KeyringSecretStore {
    /// Creates a keyring-backed secret store.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError> {
        match keyring_entry(key)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(keyring_err(&err)),
        }
    }

    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError> {
        debug!(key = %key.as_storage_id(), "storing client token");
        keyring_entry(key)?
            .set_password(token)
            .map_err(|err| keyring_err(&err))
    }

    fn delete(&self, key: &SecretKey) -> Result<(), CoreError> {
        debug!(key = %key.as_storage_id(), "deleting client token");
        match keyring_entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(keyring_err(&err)),
        }
    }
}

fn keyring_entry(key: &SecretKey) -> Result<keyring::Entry, CoreError> {
    keyring::Entry::new(KEYRING_SERVICE, &key.as_storage_id()).map_err(|err| keyring_err(&err))
}

fn keyring_err(err: &keyring::Error) -> CoreError {
    match err {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            CoreError::SecretStore(format!(
                "OS keyring unavailable ({err}); set `backend = \"file\"` under [secrets] in config.toml to store tokens in a 0600 file"
            ))
        }
        _ => secret_err(err),
    }
}

fn secret_err(err: impl std::fmt::Display) -> CoreError {
    CoreError::SecretStore(err.to_string())
}

fn temp_sibling(path: &Path) -> PathBuf {
    static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().map_or_else(
        || "secrets.json".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    path.with_file_name(format!(".{name}.{}.{seq}.tmp", std::process::id()))
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> Result<PathBuf, CoreError> {
    for _ in 0..3 {
        let tmp_path = temp_sibling(path);
        match create_private_file(&tmp_path) {
            Ok(mut file) => {
                let written = file
                    .write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .map_err(secret_err);
                drop(file);
                match written {
                    Ok(()) => return Ok(tmp_path),
                    Err(err) => {
                        let _ = fs::remove_file(&tmp_path);
                        return Err(err);
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(secret_err(err)),
        }
    }
    Err(secret_err("no free temporary secret file name"))
}

fn create_private_file(path: &Path) -> std::io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

fn create_private_dir(path: &Path) -> Result<(), CoreError> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path).map_err(secret_err)?;
    restrict_permissions(path, 0o700);
    Ok(())
}

fn restrict_permissions(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        use tracing::warn;
        if let Err(err) = fs::set_permissions(path, fs::Permissions::from_mode(mode)) {
            warn!(error = %err, path = %path.display(), "could not restrict secret file permissions");
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use claveso_core::{ClientFlavor, ProfileId};

    use super::*;

    fn unique_secret_file() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("claveso-secrets-test-{}-{id}", std::process::id()))
            .join("secrets.json")
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).map_or(0, |meta| meta.permissions().mode() & 0o777)
    }

    #[test]
    fn read_repairs_a_world_readable_file() -> Result<(), CoreError> {
        let path = unique_secret_file();
        let parent = path
            .parent()
            .ok_or_else(|| secret_err("secret file has no parent"))?
            .to_path_buf();
        create_private_dir(&parent)?;
        fs::write(&path, r#"{"local:tui":"token"}"#).map_err(secret_err)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).map_err(secret_err)?;

        let store = FileSecretStore::new(&path);
        let key = SecretKey::new(ProfileId::new("local")?, ClientFlavor::Tui);
        assert_eq!(store.get(&key)?.as_deref(), Some("token"));
        assert_eq!(mode(&path), 0o600);

        let _ = fs::remove_dir_all(parent);
        Ok(())
    }

    #[test]
    fn private_file_refuses_an_existing_file() -> Result<(), CoreError> {
        let path = unique_secret_file();
        let parent = path
            .parent()
            .ok_or_else(|| secret_err("secret file has no parent"))?
            .to_path_buf();
        create_private_dir(&parent)?;
        fs::write(&path, b"stale").map_err(secret_err)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).map_err(secret_err)?;

        let err = create_private_file(&path).err().map(|err| err.kind());
        assert_eq!(err, Some(std::io::ErrorKind::AlreadyExists));
        assert_eq!(fs::read(&path).map_err(secret_err)?, b"stale");
        assert_eq!(mode(&path), 0o644);

        let _ = fs::remove_dir_all(parent);
        Ok(())
    }

    #[test]
    fn private_dir_restricts_an_existing_directory() -> Result<(), CoreError> {
        let path = unique_secret_file();
        let parent = path
            .parent()
            .ok_or_else(|| secret_err("secret file has no parent"))?
            .to_path_buf();
        fs::create_dir_all(&parent).map_err(secret_err)?;
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).map_err(secret_err)?;

        create_private_dir(&parent)?;
        assert_eq!(mode(&parent), 0o700);

        let _ = fs::remove_dir_all(parent);
        Ok(())
    }
}
