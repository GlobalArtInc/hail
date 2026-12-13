use std::sync::Arc;

use crate::auth::{MemorySecretStore, SecretStore, SecretStoreError, StoreUnavailable};
use crate::secrets::SecretStoreChoice;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    DataProtectionKeychain,
    SecretService,
    LoginKeychain,
    Memory,
    Ephemeral { reason: StoreUnavailable },
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DataProtectionKeychain => "data_protection_keychain",
            Self::SecretService => "secret_service",
            Self::LoginKeychain => "login_keychain",
            Self::Memory => "memory",
            Self::Ephemeral { .. } => "ephemeral",
        }
    }
}

pub(crate) struct Probed {
    pub(crate) store: Arc<dyn SecretStore>,
    pub(crate) backend: Backend,
    pub(crate) probe: Result<(), SecretStoreError>,
}

pub fn open_secret_store(choice: SecretStoreChoice) -> (Arc<dyn SecretStore>, Backend) {
    open(choice, system_store, login_keychain)
}

fn open(
    choice: SecretStoreChoice,
    system: impl FnOnce() -> Probed,
    login: impl FnOnce() -> Option<Arc<dyn SecretStore>>,
) -> (Arc<dyn SecretStore>, Backend) {
    let (store, backend) = choose(choice, system, login);
    record(choice, backend);
    (store, backend)
}

fn choose(
    choice: SecretStoreChoice,
    system: impl FnOnce() -> Probed,
    login: impl FnOnce() -> Option<Arc<dyn SecretStore>>,
) -> (Arc<dyn SecretStore>, Backend) {
    match choice {
        SecretStoreChoice::Memory => (memory(), Backend::Memory),
        SecretStoreChoice::LoginKeychain => match login() {
            Some(store) => (store, Backend::LoginKeychain),
            None => ephemeral(StoreUnavailable::UnsupportedPlatform),
        },
        SecretStoreChoice::Auto => {
            let probed = system();
            match probed.probe {
                Ok(()) => (probed.store, probed.backend),
                Err(SecretStoreError::Unavailable(reason)) => ephemeral(reason),
                Err(error) => {
                    tracing::warn!(
                        backend = probed.backend.as_str(),
                        %error,
                        "the secret store answered its probe with an error"
                    );
                    (probed.store, probed.backend)
                }
            }
        }
    }
}

fn memory() -> Arc<dyn SecretStore> {
    Arc::new(MemorySecretStore::new())
}

fn ephemeral(reason: StoreUnavailable) -> (Arc<dyn SecretStore>, Backend) {
    (memory(), Backend::Ephemeral { reason })
}

fn record(choice: SecretStoreChoice, backend: Backend) {
    match backend {
        Backend::Ephemeral { reason } => tracing::warn!(
            choice = choice.as_str(),
            backend = backend.as_str(),
            reason = reason.as_str(),
            "secrets live in memory only and sign-in is needed after every start"
        ),
        Backend::LoginKeychain | Backend::Memory => tracing::warn!(
            choice = choice.as_str(),
            backend = backend.as_str(),
            "a development secret store was chosen explicitly"
        ),
        Backend::DataProtectionKeychain | Backend::SecretService => tracing::info!(
            choice = choice.as_str(),
            backend = backend.as_str(),
            "secret store opened"
        ),
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn system_store() -> Probed {
    crate::secrets::keychain::data_protection()
}

#[cfg(target_os = "linux")]
fn system_store() -> Probed {
    crate::secrets::freedesktop::session()
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux")))]
fn system_store() -> Probed {
    Probed {
        store: memory(),
        backend: Backend::Memory,
        probe: Err(SecretStoreError::Unavailable(
            StoreUnavailable::UnsupportedPlatform,
        )),
    }
}

#[cfg(target_os = "macos")]
fn login_keychain() -> Option<Arc<dyn SecretStore>> {
    Some(crate::secrets::keychain::login())
}

#[cfg(not(target_os = "macos"))]
fn login_keychain() -> Option<Arc<dyn SecretStore>> {
    None
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
