use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SecretKind {
    RefreshToken,
    DeviceId,
}

impl SecretKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RefreshToken => "refresh_token",
            Self::DeviceId => "device_id",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SecretKey {
    kind: SecretKind,
    issuer: String,
}

impl SecretKey {
    pub fn new(kind: SecretKind, issuer: &Issuer) -> SecretKey {
        SecretKey {
            kind,
            issuer: issuer.as_str().to_owned(),
        }
    }

    pub fn kind(&self) -> SecretKind {
        self.kind
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn account(&self) -> String {
        format!("{} {}", self.kind.as_str(), self.issuer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SecretStoreError {
    #[error("the secret store is unavailable: {0}")]
    Unavailable(String),
    #[error("the secret store failed: {0}")]
    Failed(String),
}

pub trait SecretStore: Send + Sync {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError>;

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError>;

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError>;
}

#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<BTreeMap<SecretKey, Secret>>,
}

impl MemorySecretStore {
    pub fn new() -> MemorySecretStore {
        MemorySecretStore::default()
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, BTreeMap<SecretKey, Secret>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for MemorySecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries = self.entries();
        f.debug_struct("MemorySecretStore")
            .field("keys", &entries.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl SecretStore for MemorySecretStore {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Ok(self.entries().get(key).cloned())
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        self.entries().insert(key.clone(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        self.entries().remove(key);
        Ok(())
    }
}

async fn blocking<T, F>(store: &Arc<dyn SecretStore>, work: F) -> Result<T, SecretStoreError>
where
    T: Send + 'static,
    F: FnOnce(&dyn SecretStore) -> Result<T, SecretStoreError> + Send + 'static,
{
    let store = Arc::clone(store);
    tokio::task::spawn_blocking(move || work(store.as_ref()))
        .await
        .map_err(|_| SecretStoreError::Failed("the secret store task stopped".to_owned()))?
}

pub(crate) async fn load(
    store: &Arc<dyn SecretStore>,
    key: SecretKey,
) -> Result<Option<Secret>, SecretStoreError> {
    blocking(store, move |store| store.load(&key)).await
}

pub(crate) async fn save(
    store: &Arc<dyn SecretStore>,
    key: SecretKey,
    value: Secret,
) -> Result<(), SecretStoreError> {
    blocking(store, move |store| store.save(&key, &value)).await
}

pub(crate) async fn delete(
    store: &Arc<dyn SecretStore>,
    key: SecretKey,
) -> Result<(), SecretStoreError> {
    blocking(store, move |store| store.delete(&key)).await
}
