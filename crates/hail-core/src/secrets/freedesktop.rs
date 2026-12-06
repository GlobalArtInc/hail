use std::collections::HashMap;
use std::sync::Arc;

use hail_proto::Secret;
use secret_service::blocking::{Collection, SecretService};
use secret_service::{EncryptionType, Error as ServiceError};
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zeroize::Zeroizing;

use super::SERVICE;
use super::account::Account;
use super::open::{Backend, Probed};
use super::text::into_secret;
use crate::auth::{SecretKey, SecretStore, SecretStoreError, StoreUnavailable};

const SERVICE_ATTRIBUTE: &str = "service";
const ACCOUNT_ATTRIBUTE: &str = "account";
const ITEM_LABEL: &str = "Hail";
const CONTENT_TYPE: &str = "text/plain; charset=utf8";
const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";
const NAME_HAS_NO_OWNER: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";

pub(crate) struct SecretServiceStore {
    service: String,
    address: Option<String>,
}

pub(crate) fn session() -> Probed {
    let store = session_store();
    let probe = store.probe();
    Probed {
        store: Arc::new(store),
        backend: Backend::SecretService,
        probe,
    }
}

fn session_store() -> SecretServiceStore {
    SecretServiceStore::new(SERVICE, None)
}

impl SecretServiceStore {
    fn new(service: &str, address: Option<&str>) -> SecretServiceStore {
        SecretServiceStore {
            service: service.to_owned(),
            address: address.map(str::to_owned),
        }
    }

    fn probe(&self) -> Result<(), SecretStoreError> {
        let service = self.connect()?;
        service
            .get_default_collection()
            .map(drop)
            .map_err(default_collection_error)
    }

    fn connect<'a>(&self) -> Result<SecretService<'a>, SecretStoreError> {
        let connection = match &self.address {
            None => Connection::session(),
            Some(address) => Builder::address(address.as_str()).and_then(Builder::build),
        }
        .map_err(|_| SecretStoreError::Unavailable(StoreUnavailable::NoSessionBus))?;
        SecretService::connect_with_existing(EncryptionType::Dh, connection).map_err(session_error)
    }

    fn with_collection<T>(
        &self,
        action: impl FnOnce(&Collection<'_>) -> Result<T, ServiceError>,
    ) -> Result<T, SecretStoreError> {
        let service = self.connect()?;
        let collection = service
            .get_default_collection()
            .map_err(default_collection_error)?;
        if collection.is_locked().map_err(service_error)? {
            collection.unlock().map_err(service_error)?;
        }
        action(&collection).map_err(service_error)
    }

    fn attributes<'a>(&'a self, account: &'a Account) -> HashMap<&'a str, &'a str> {
        HashMap::from([
            (SERVICE_ATTRIBUTE, self.service.as_str()),
            (ACCOUNT_ATTRIBUTE, account.as_str()),
        ])
    }
}

impl SecretStore for SecretServiceStore {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        let account = Account::of(key)?;
        let found = self.with_collection(|collection| {
            let items = collection.search_items(self.attributes(&account))?;
            let Some(item) = items.first() else {
                return Ok(None);
            };
            if item.is_locked()? {
                item.unlock()?;
            }
            Ok(Some(Zeroizing::new(item.get_secret()?)))
        })?;
        match found {
            Some(mut buffer) => into_secret(&mut buffer).map(Some),
            None => Ok(None),
        }
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        let account = Account::of(key)?;
        self.with_collection(|collection| {
            collection
                .create_item(
                    ITEM_LABEL,
                    self.attributes(&account),
                    value.expose().as_bytes(),
                    true,
                    CONTENT_TYPE,
                )
                .map(drop)
        })
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        let account = Account::of(key)?;
        self.with_collection(|collection| {
            for item in collection.search_items(self.attributes(&account))? {
                item.delete()?;
            }
            Ok(())
        })
    }
}

fn default_collection_error(error: ServiceError) -> SecretStoreError {
    match error {
        ServiceError::NoResult => {
            SecretStoreError::Unavailable(StoreUnavailable::NoDefaultCollection)
        }
        other => service_error(other),
    }
}

fn session_error(error: ServiceError) -> SecretStoreError {
    match error {
        ServiceError::Unavailable | ServiceError::Zbus(_) | ServiceError::ZbusFdo(_) => {
            SecretStoreError::Unavailable(StoreUnavailable::NoSecretService)
        }
        other => service_error(other),
    }
}

fn service_error(error: ServiceError) -> SecretStoreError {
    match error {
        ServiceError::Unavailable => {
            SecretStoreError::Unavailable(StoreUnavailable::NoSecretService)
        }
        ServiceError::Zbus(zbus::Error::MethodError(name, _, _))
            if name.as_str() == SERVICE_UNKNOWN || name.as_str() == NAME_HAS_NO_OWNER =>
        {
            SecretStoreError::Unavailable(StoreUnavailable::NoSecretService)
        }
        ServiceError::Zbus(zbus::Error::FDO(error))
            if matches!(
                *error,
                zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
            ) =>
        {
            SecretStoreError::Unavailable(StoreUnavailable::NoSecretService)
        }
        ServiceError::ZbusFdo(
            zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_),
        ) => SecretStoreError::Unavailable(StoreUnavailable::NoSecretService),
        ServiceError::Locked => SecretStoreError::Locked,
        ServiceError::Prompt => SecretStoreError::Denied,
        ServiceError::PromptDisconnected => {
            SecretStoreError::Failed("the secret service prompt was interrupted")
        }
        ServiceError::NoResult => SecretStoreError::Failed("the secret service returned no result"),
        ServiceError::Crypto(_) => SecretStoreError::Failed("the secret service encryption failed"),
        _ => SecretStoreError::Failed("the secret service call failed"),
    }
}

#[cfg(test)]
#[path = "freedesktop_tests.rs"]
mod tests;
