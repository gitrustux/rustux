//! ## KeyringStorage
//!
//! On Rustica (2026-12-10, AP3) there is no OS keyring yet (a keyring
//! service is planned): this storage is never supported, so termscp keeps
//! bookmarks' passwords encrypted in its own file storage, as on systems
//! without a keyring.

use super::{KeyStorage, KeyStorageError};

pub struct KeyringStorage {
    _username: String,
}

impl KeyringStorage {
    pub fn new(username: &str) -> Self {
        KeyringStorage { _username: username.to_string() }
    }
}

impl KeyStorage for KeyringStorage {
    fn get_key(&self, _storage_id: &str) -> Result<String, KeyStorageError> {
        Err(KeyStorageError::ProviderError)
    }

    fn set_key(&self, _storage_id: &str, _key: &str) -> Result<(), KeyStorageError> {
        Err(KeyStorageError::ProviderError)
    }

    fn is_supported(&self) -> bool {
        false
    }
}
