use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::store::OrgScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SecretRef(Uuid);

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.hyphenated(), f)
    }
}

impl FromStr for SecretRef {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<SecretRef, uuid::Error> {
        Uuid::parse_str(text).map(SecretRef)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the secret was not found")]
    NotFound,
    #[error("the secret store failed")]
    Failed,
}

pub type SecretFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SecretError>> + Send + 'a>>;

pub trait SecretStore: Send + Sync {
    fn put<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, SecretRef>;

    fn get<'a>(
        &'a self,
        scope: &'a OrgScope,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>>;

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()>;

    fn delete<'a>(&'a self, scope: &'a OrgScope, reference: &'a SecretRef) -> SecretFuture<'a, ()>;
}

type Entries = HashMap<(Uuid, SecretRef), Zeroizing<Vec<u8>>>;

#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<Entries>,
}

impl fmt::Debug for MemorySecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemorySecretStore")
            .field("entries", &self.len())
            .finish()
    }
}

impl MemorySecretStore {
    pub fn new() -> MemorySecretStore {
        MemorySecretStore::default()
    }

    pub fn len(&self) -> usize {
        self.entries().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemorySecretStore {
    fn put<'a>(
        &'a self,
        scope: &'a OrgScope,
        _purpose: &'a str,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, SecretRef> {
        let reference = SecretRef(Uuid::now_v7());
        self.entries().insert(
            (scope.org_id(), reference),
            Zeroizing::new(plaintext.to_vec()),
        );
        Box::pin(std::future::ready(Ok(reference)))
    }

    fn get<'a>(
        &'a self,
        scope: &'a OrgScope,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>> {
        let found = self
            .entries()
            .get(&(scope.org_id(), *reference))
            .map(|value| Zeroizing::new(value.to_vec()))
            .ok_or(SecretError::NotFound);
        Box::pin(std::future::ready(found))
    }

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()> {
        let replaced = match self.entries().get_mut(&(scope.org_id(), *reference)) {
            Some(value) => {
                *value = Zeroizing::new(plaintext.to_vec());
                Ok(())
            }
            None => Err(SecretError::NotFound),
        };
        Box::pin(std::future::ready(replaced))
    }

    fn delete<'a>(&'a self, scope: &'a OrgScope, reference: &'a SecretRef) -> SecretFuture<'a, ()> {
        let deleted = self
            .entries()
            .remove(&(scope.org_id(), *reference))
            .map(drop)
            .ok_or(SecretError::NotFound);
        Box::pin(std::future::ready(deleted))
    }
}
