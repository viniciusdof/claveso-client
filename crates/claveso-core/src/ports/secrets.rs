use std::collections::HashMap;
use std::sync::Mutex;

use crate::CoreError;
use crate::config::{ClientFlavor, ProfileId};

/// Per-client credential key isolating tokens across client flavors on one machine.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretKey {
    /// Server profile identifier.
    pub profile_id: ProfileId,
    /// Client flavor identifier.
    pub client_flavor: ClientFlavor,
}

impl SecretKey {
    /// Creates a secret key for `(profile_id, client_flavor)`.
    #[must_use]
    pub const fn new(profile_id: ProfileId, client_flavor: ClientFlavor) -> Self {
        Self {
            profile_id,
            client_flavor,
        }
    }

    /// Formats a stable storage key string.
    #[must_use]
    pub fn as_storage_id(&self) -> String {
        format!(
            "{}:{}",
            self.profile_id.as_str(),
            self.client_flavor.as_key()
        )
    }
}

/// Platform credential store for per-device Bearer tokens.
pub trait SecretStore: Send + Sync {
    /// Loads a stored Bearer token, returning `Ok(None)` when absent.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SecretStore`] on storage failure.
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError>;

    /// Saves or overwrites a Bearer token.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SecretStore`] on storage failure.
    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError>;

    /// Deletes a stored Bearer token if present.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SecretStore`] on storage failure.
    fn delete(&self, key: &SecretKey) -> Result<(), CoreError>;
}

/// Ephemeral in-memory [`SecretStore`] for tests and non-persistent sessions.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    entries: Mutex<HashMap<SecretKey, String>>,
}

impl InMemorySecretStore {
    fn lock_entries(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<SecretKey, String>>, CoreError> {
        self.entries
            .lock()
            .map_err(|_| CoreError::SecretStore("secret store lock poisoned".to_owned()))
    }
}

impl SecretStore for InMemorySecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>, CoreError> {
        Ok(self.lock_entries()?.get(key).cloned())
    }

    fn set(&self, key: &SecretKey, token: &str) -> Result<(), CoreError> {
        self.lock_entries()?.insert(key.clone(), token.to_owned());
        Ok(())
    }

    fn delete(&self, key: &SecretKey) -> Result<(), CoreError> {
        self.lock_entries()?.remove(key);
        Ok(())
    }
}
