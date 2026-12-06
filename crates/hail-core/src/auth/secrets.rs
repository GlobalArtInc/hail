use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use sha2::{Digest, Sha256};
use thiserror::Error;

const ACCOUNT_DOMAIN: &[u8] = b"hail.secret-key.v1";
pub(crate) const ACCOUNT_HASH_LEN: usize = 32;
const LOCAL_ISSUER: &str = "local";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SecretKind {
    RefreshToken,
    DeviceId,
    SipPassword,
    ManualPassword,
}

impl SecretKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RefreshToken => "refresh_token",
            Self::DeviceId => "device_id",
            Self::SipPassword => "sip_password",
            Self::ManualPassword => "manual_password",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SecretKey {
    kind: SecretKind,
    issuer: String,
    subject: Option<String>,
}

impl SecretKey {
    pub fn new(kind: SecretKind, issuer: &Issuer) -> SecretKey {
        SecretKey {
            kind,
            issuer: issuer.as_str().to_owned(),
            subject: None,
        }
    }

    pub fn sip_password(issuer: &Issuer, account_id: &str) -> SecretKey {
        SecretKey {
            kind: SecretKind::SipPassword,
            issuer: issuer.as_str().to_owned(),
            subject: Some(account_id.to_owned()),
        }
    }

    pub fn manual_password(account_id: &str) -> SecretKey {
        SecretKey {
            kind: SecretKind::ManualPassword,
            issuer: LOCAL_ISSUER.to_owned(),
            subject: Some(account_id.to_owned()),
        }
    }

    pub fn kind(&self) -> SecretKind {
        self.kind
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn subject(&self) -> Option<&str> {
        self.subject.as_deref()
    }

    pub fn account(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(ACCOUNT_DOMAIN);
        hash.update([0]);
        hash.update(self.issuer.as_bytes());
        if let Some(subject) = &self.subject {
            hash.update([0]);
            hash.update(subject.as_bytes());
        }
        let mut account = String::with_capacity(self.kind.as_str().len() + 1 + ACCOUNT_HASH_LEN);
        account.push_str(self.kind.as_str());
        account.push('.');
        for byte in &hash.finalize()[..ACCOUNT_HASH_LEN / 2] {
            account.push(char::from(HEX[usize::from(byte >> 4)]));
            account.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        account
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum StoreUnavailable {
    #[error("the app is not entitled to use the keychain")]
    MissingEntitlement,
    #[error("no keychain is available")]
    NoKeychain,
    #[error("no session bus is reachable")]
    NoSessionBus,
    #[error("no secret service is running on the session bus")]
    NoSecretService,
    #[error("the secret service has no default collection")]
    NoDefaultCollection,
    #[error("this platform has no supported secret store")]
    UnsupportedPlatform,
}

impl StoreUnavailable {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingEntitlement => "missing_entitlement",
            Self::NoKeychain => "no_keychain",
            Self::NoSessionBus => "no_session_bus",
            Self::NoSecretService => "no_secret_service",
            Self::NoDefaultCollection => "no_default_collection",
            Self::UnsupportedPlatform => "unsupported_platform",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SecretStoreError {
    #[error("the secret store is unavailable: {0}")]
    Unavailable(StoreUnavailable),
    #[error("the secret store is locked")]
    Locked,
    #[error("access to the secret store was denied")]
    Denied,
    #[error("the secret store failed with status {0}")]
    Status(i32),
    #[error("the secret store failed: {0}")]
    Failed(&'static str),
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
        .map_err(|_| SecretStoreError::Failed("the secret store task stopped"))?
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
