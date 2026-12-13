use std::io;
use std::sync::Mutex;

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

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn logged<T>(work: impl FnOnce() -> T) -> (T, String) {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let result = tracing::subscriber::with_default(subscriber, work);
    let text = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    (result, text)
}

fn without_secrets(log: &str, store: &Arc<dyn SecretStore>) {
    keeps_secrets_in_memory(store);
    for secret in ["token", "hail.example.com", "refresh_token."] {
        assert!(!log.contains(secret), "{secret} leaked into {log}");
    }
}

#[test]
fn opening_records_an_ephemeral_store_with_its_reason() {
    let ((store, backend), log) = logged(|| {
        open(
            SecretStoreChoice::Auto,
            move || Probed {
                store: memory(),
                backend: Backend::SecretService,
                probe: Err(SecretStoreError::Unavailable(
                    StoreUnavailable::NoSecretService,
                )),
            },
            never_login,
        )
    });
    assert_eq!(
        backend,
        Backend::Ephemeral {
            reason: StoreUnavailable::NoSecretService
        }
    );
    assert!(log.contains(" WARN "), "{log}");
    assert!(log.contains("backend=\"ephemeral\""), "{log}");
    assert!(log.contains("reason=\"no_secret_service\""), "{log}");
    without_secrets(&log, &store);
}

#[test]
fn opening_records_an_explicit_development_store() {
    let ((store, backend), log) = logged(|| {
        open(SecretStoreChoice::LoginKeychain, never_system, || {
            Some(memory())
        })
    });
    assert_eq!(backend, Backend::LoginKeychain);
    assert!(log.contains(" WARN "), "{log}");
    assert!(log.contains("choice=\"login-keychain\""), "{log}");
    assert!(log.contains("backend=\"login_keychain\""), "{log}");
    without_secrets(&log, &store);
}

#[test]
fn opening_the_memory_store_records_it() {
    let ((store, backend), log) = logged(|| open_secret_store(SecretStoreChoice::Memory));
    assert_eq!(backend, Backend::Memory);
    assert!(log.contains("backend=\"memory\""), "{log}");
    without_secrets(&log, &store);
}

#[test]
fn opening_records_a_system_store_and_a_failed_probe() {
    let ((_, backend), log) = logged(|| {
        open(
            SecretStoreChoice::Auto,
            system(Err(SecretStoreError::Failed("probe"))),
            never_login,
        )
    });
    assert_eq!(backend, Backend::DataProtectionKeychain);
    assert!(
        log.contains("the secret store answered its probe with an error"),
        "{log}"
    );
    assert!(log.contains(" INFO "), "{log}");
    assert!(
        log.contains("backend=\"data_protection_keychain\""),
        "{log}"
    );
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[test]
fn apple_platforms_use_the_data_protection_keychain_and_only_macos_has_a_login_keychain() {
    assert_eq!(system_store().backend, Backend::DataProtectionKeychain);
    let login = if cfg!(target_os = "macos") {
        Backend::LoginKeychain
    } else {
        Backend::Ephemeral {
            reason: StoreUnavailable::UnsupportedPlatform,
        }
    };
    assert_eq!(open_secret_store(SecretStoreChoice::LoginKeychain).1, login);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn only_macos_has_a_login_keychain() {
    assert!(login_keychain().is_none());
}
