use hail_proto::Secret;
use hail_proto::discovery::Issuer;

use super::*;
use crate::auth::{SecretKey, SecretKind};

struct Untouchable;

impl SecretStore for Untouchable {
    fn load(&self, _: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        panic!("the refused store was used")
    }

    fn save(&self, _: &SecretKey, _: &Secret) -> Result<(), SecretStoreError> {
        panic!("the refused store was used")
    }

    fn delete(&self, _: &SecretKey) -> Result<(), SecretStoreError> {
        panic!("the refused store was used")
    }
}

fn system(probe: Result<(), SecretStoreError>) -> impl FnOnce() -> Probed {
    move || Probed {
        store: Arc::new(Untouchable),
        backend: Backend::DataProtectionKeychain,
        probe,
    }
}

fn never_system() -> Probed {
    panic!("the system store was probed")
}

fn never_login() -> Option<Arc<dyn SecretStore>> {
    panic!("the login keychain was opened")
}

fn same(left: &Arc<dyn SecretStore>, right: &Arc<dyn SecretStore>) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(left), Arc::as_ptr(right))
}

fn keeps_secrets_in_memory(store: &Arc<dyn SecretStore>) {
    let issuer: Issuer = "https://hail.example.com".parse().unwrap();
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);
    store.save(&key, &Secret::new("token")).unwrap();
    assert_eq!(store.load(&key).unwrap().unwrap().expose(), "token");
}

#[test]
fn auto_uses_the_system_store_that_answers_its_probe() {
    let store: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    let given = Arc::clone(&store);
    let (opened, backend) = choose(
        SecretStoreChoice::Auto,
        move || Probed {
            store: given,
            backend: Backend::SecretService,
            probe: Ok(()),
        },
        never_login,
    );
    assert_eq!(backend, Backend::SecretService);
    assert!(same(&opened, &store));
}

#[test]
fn auto_without_an_entitlement_is_ephemeral_and_never_the_login_keychain() {
    for reason in [
        StoreUnavailable::MissingEntitlement,
        StoreUnavailable::NoKeychain,
        StoreUnavailable::NoSessionBus,
        StoreUnavailable::NoSecretService,
        StoreUnavailable::NoDefaultCollection,
        StoreUnavailable::UnsupportedPlatform,
    ] {
        let (store, backend) = choose(
            SecretStoreChoice::Auto,
            system(Err(SecretStoreError::Unavailable(reason))),
            never_login,
        );
        assert_eq!(backend, Backend::Ephemeral { reason });
        keeps_secrets_in_memory(&store);
    }
}

#[test]
fn auto_keeps_a_present_store_that_failed_its_probe_for_another_reason() {
    for error in [
        SecretStoreError::Locked,
        SecretStoreError::Denied,
        SecretStoreError::Status(-4),
        SecretStoreError::Failed("probe"),
    ] {
        let present: Arc<dyn SecretStore> = Arc::new(Untouchable);
        let given = Arc::clone(&present);
        let (store, backend) = choose(
            SecretStoreChoice::Auto,
            move || Probed {
                store: given,
                backend: Backend::DataProtectionKeychain,
                probe: Err(error),
            },
            never_login,
        );
        assert_eq!(backend, Backend::DataProtectionKeychain);
        assert!(same(&store, &present));
    }
}

#[test]
fn the_login_keychain_is_used_only_when_chosen() {
    let login: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    let given = Arc::clone(&login);
    let (store, backend) = choose(SecretStoreChoice::LoginKeychain, never_system, move || {
        Some(given)
    });
    assert_eq!(backend, Backend::LoginKeychain);
    assert!(same(&store, &login));
}

#[test]
fn a_platform_without_a_login_keychain_falls_back_to_memory() {
    let (store, backend) = choose(SecretStoreChoice::LoginKeychain, never_system, || None);
    assert_eq!(
        backend,
        Backend::Ephemeral {
            reason: StoreUnavailable::UnsupportedPlatform
        }
    );
    keeps_secrets_in_memory(&store);
}

#[test]
fn memory_touches_no_platform_store() {
    let (store, backend) = choose(SecretStoreChoice::Memory, never_system, never_login);
    assert_eq!(backend, Backend::Memory);
    keeps_secrets_in_memory(&store);
}

#[test]
fn backend_names_are_stable() {
    let names: Vec<&str> = [
        Backend::DataProtectionKeychain,
        Backend::SecretService,
        Backend::LoginKeychain,
        Backend::Memory,
        Backend::Ephemeral {
            reason: StoreUnavailable::NoSessionBus,
        },
    ]
    .into_iter()
    .map(Backend::as_str)
    .collect();
    assert_eq!(
        names,
        [
            "data_protection_keychain",
            "secret_service",
            "login_keychain",
            "memory",
            "ephemeral"
        ]
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn only_macos_has_a_login_keychain() {
    assert!(login_keychain().is_none());
}
