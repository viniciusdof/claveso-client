//! OS keyring secret storage with explicit owner-only `0600` file fallback.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use claveso_core::{CoreError, SecretKey, SecretStore};
use tracing::{debug, warn};

const KEYRING_SERVICE: &str = "claveso";

/// Active storage backend used by [`DesktopSecretStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretBackend {
    /// Native OS keyring (macOS Keychain, Linux `SecretService`, Windows Credential Manager).
    Keyring,
    /// Owner-only `0600` JSON file fallback (for SSH/headless environments).
    FileFallback,
}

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
        let raw = fs::read_to_string(&self.path).map_err(secret_err)?;
        if raw.trim().is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_str(&raw).map_err(secret_err)
    }

    fn write_map(&self, entries: &BTreeMap<String, String>) -> Result<(), CoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(secret_err)?;
        }
        let payload = serde_json::to_vec_pretty(entries).map_err(secret_err)?;
        let tmp_path = temp_sibling(&self.path);
        write_owner_only(&tmp_path, &payload)?;
        fs::rename(&tmp_path, &self.path).map_err(secret_err)?;
        enforce_owner_only(&self.path)?;
        Ok(())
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

/// Desktop [`SecretStore`] preferring the OS keyring with an explicit `0600` file fallback.
#[derive(Debug)]
pub struct DesktopSecretStore {
    fallback: FileSecretStore,
    use_fallback: AtomicBool,
}

impl DesktopSecretStore {
    /// Creates a [`DesktopSecretStore`] using `fallback_path` when the OS keyring is unavailable.
    #[must_use]
    pub fn new(fallback_path: impl Into<PathBuf>) -> Self {
        Self {
            fallback: FileSecretStore::new(fallback_path),
            use_fallback: AtomicBool::new(false),
        }
    }

    /// Returns which backend is currently active.
    #[must_use]
    pub fn active_backend(&self) -> SecretBackend {
        if self.use_fallback.load(Ordering::Relaxed) {
            SecretBackend::FileFallback
        } else {
            SecretBackend::Keyring
        }
    }

    fn switch_to_fallback(&self, reason: &keyring::Error) {
        if !self.use_fallback.swap(true, Ordering::SeqCst) {
            warn!(
                error = %reason,
                "OS keyring unavailable; falling back to 0600 secret file"
            );
        }
    }
}

impl SecretStore for DesktopSecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError> {
        if self.use_fallback.load(Ordering::Relaxed) {
            return self.fallback.get(key);
        }
        let storage_id = key.as_storage_id();
        match keyring::Entry::new(KEYRING_SERVICE, &storage_id) {
            Ok(entry) => match entry.get_password() {
                Ok(token) => Ok(Some(token)),
                Err(keyring::Error::NoEntry) => self.fallback.get(key),
                Err(err) if is_keyring_unavailable(&err) => {
                    self.switch_to_fallback(&err);
                    self.fallback.get(key)
                }
                Err(err) => Err(secret_err(err)),
            },
            Err(err) if is_keyring_unavailable(&err) => {
                self.switch_to_fallback(&err);
                self.fallback.get(key)
            }
            Err(err) => Err(secret_err(err)),
        }
    }

    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError> {
        let storage_id = key.as_storage_id();
        debug!(key = %storage_id, "storing client token");
        if self.use_fallback.load(Ordering::Relaxed) {
            return self.fallback.set(key, token);
        }
        match keyring::Entry::new(KEYRING_SERVICE, &storage_id) {
            Ok(entry) => match entry.set_password(token) {
                Ok(()) => {
                    let _ = self.fallback.delete(key);
                    Ok(())
                }
                Err(err) if is_keyring_unavailable(&err) => {
                    self.switch_to_fallback(&err);
                    self.fallback.set(key, token)
                }
                Err(err) => Err(secret_err(err)),
            },
            Err(err) if is_keyring_unavailable(&err) => {
                self.switch_to_fallback(&err);
                self.fallback.set(key, token)
            }
            Err(err) => Err(secret_err(err)),
        }
    }

    fn delete(&self, key: &SecretKey) -> Result<(), CoreError> {
        let storage_id = key.as_storage_id();
        debug!(key = %storage_id, "deleting client token");
        if !self.use_fallback.load(Ordering::Relaxed)
            && let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &storage_id)
        {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(err) if is_keyring_unavailable(&err) => self.switch_to_fallback(&err),
                Err(err) => return Err(secret_err(err)),
            }
        }
        self.fallback.delete(key)
    }
}

fn is_keyring_unavailable(err: &keyring::Error) -> bool {
    matches!(
        err,
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_)
    )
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

fn write_owner_only(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(secret_err)?;
    file.write_all(bytes).map_err(secret_err)?;
    file.sync_all().map_err(secret_err)?;
    Ok(())
}

#[cfg_attr(
    not(unix),
    expect(
        clippy::unnecessary_wraps,
        reason = "unix enforces 0600 permissions and returns io errors"
    )
)]
fn enforce_owner_only(path: &Path) -> Result<(), CoreError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(secret_err)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
