use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use hail_core::auth::{MemorySecretStore, SecretKey, SecretStore, SecretStoreError};
use hail_proto::Secret;

use super::lock;

pub struct GuardedStore {
    inner: Arc<MemorySecretStore>,
    pub undeletable: Mutex<BTreeSet<SecretKey>>,
    pub unsavable: Mutex<BTreeSet<SecretKey>>,
}

impl GuardedStore {
    pub fn new(inner: Arc<MemorySecretStore>) -> GuardedStore {
        GuardedStore {
            inner,
            undeletable: Mutex::new(BTreeSet::new()),
            unsavable: Mutex::new(BTreeSet::new()),
        }
    }
}

impl SecretStore for GuardedStore {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        self.inner.load(key)
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        if lock(&self.unsavable).contains(key) {
            return Err(SecretStoreError::Unavailable(
                "the keychain is locked".to_owned(),
            ));
        }
        self.inner.save(key, value)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        if lock(&self.undeletable).contains(key) {
            return Err(SecretStoreError::Unavailable(
                "the keychain is locked".to_owned(),
            ));
        }
        self.inner.delete(key)
    }
}
