use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use core_foundation_sys::base::OSStatus;
use hail_proto::discovery::Issuer;
use security_framework::os::macos::keychain::{CreateOptions, SecKeychain};
use security_framework_sys::base::SecKeychainRef;
use security_framework_sys::item::kSecReturnAttributes;

use super::*;
use crate::auth::SecretKind;
use crate::secrets::testing::check_contract;
use crate::secrets::{SecretStoreChoice, open_secret_store};

const TEST_SERVICE: &str = "dev.globalart.hail.test";

static COUNTER: AtomicU32 = AtomicU32::new(0);

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecKeychainLock(keychain: SecKeychainRef) -> OSStatus;
    fn SecKeychainDelete(keychain: SecKeychainRef) -> OSStatus;
    static kSecMatchLimitAll: CFStringRef;
}

struct TempKeychain {
    keychain: SecKeychain,
    path: PathBuf,
}

impl TempKeychain {
    fn new() -> TempKeychain {
        let path = std::env::temp_dir().join(format!(
            "hail-core-test-{}-{}.keychain-db",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let password = format!("hail-test-{}", std::process::id());
        let mut keychain = CreateOptions::new()
            .password(&password)
            .prompt_user(false)
            .create(&path)
            .unwrap();
        keychain.unlock(Some(&password)).unwrap();
        TempKeychain { keychain, path }
    }

    fn store(&self) -> KeychainStore {
        KeychainStore::new(TEST_SERVICE, Location::File(self.keychain.clone()))
    }
}

impl Drop for TempKeychain {
    fn drop(&mut self) {
        let status = unsafe { SecKeychainDelete(self.keychain.as_concrete_TypeRef()) };
        let _ = std::fs::remove_file(&self.path);
        assert_eq!(status, ERR_SUCCESS, "temporary keychain was not deleted");
    }
}

fn key(subject: &str) -> SecretKey {
    let issuer: Issuer = "https://hail.example.com".parse().unwrap();
    SecretKey::sip_password(&issuer, subject)
}

fn account(subject: &str) -> Account {
    Account::of(&key(subject)).unwrap()
}

fn lookup(pairs: &[(CFString, CFType)], name: CFStringRef) -> Option<CFType> {
    let name = constant(name);
    pairs
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.clone())
}

fn names(pairs: &[(CFString, CFType)]) -> Vec<String> {
    let mut names: Vec<String> = pairs.iter().map(|(key, _)| key.to_string()).collect();
    names.sort();
    names
}

fn expected_names(extra: &[CFStringRef]) -> Vec<String> {
    let mut constants = unsafe {
        vec![
            kSecClass,
            kSecAttrService,
            kSecAttrAccount,
            kSecAttrSynchronizable,
            kSecUseDataProtectionKeychain,
        ]
    };
    constants.extend_from_slice(extra);
    let mut names: Vec<String> = constants
        .iter()
        .map(|name| constant(*name).to_string())
        .collect();
    names.sort();
    names
}

fn assert_item(pairs: &[(CFString, CFType)], service: &str, data_protection: bool, account: &str) {
    let flag = |value: bool| Some(CFBoolean::from(value).into_CFType());
    assert_eq!(
        lookup(pairs, unsafe { kSecAttrSynchronizable }),
        flag(false)
    );
    assert_eq!(
        lookup(pairs, unsafe { kSecUseDataProtectionKeychain }),
        flag(data_protection)
    );
    assert_eq!(
        lookup(pairs, unsafe { kSecAttrService }),
        Some(CFString::new(service).into_CFType())
    );
    assert_eq!(
        lookup(pairs, unsafe { kSecAttrAccount }),
        Some(CFString::new(account).into_CFType())
    );
}

#[test]
fn the_system_store_is_the_data_protection_keychain_under_the_release_service() {
    let store = data_protection_store();
    let token = account("1");
    let data = WipedData::copy_from(b"value").unwrap();
    let this_device_only =
        Some(constant(unsafe { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly }).into_CFType());
    assert_eq!(
        constant(unsafe { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly }).to_string(),
        "cku"
    );

    let added = store.add_attributes(&token, &data);
    assert_item(&added, "dev.globalart.hail", true, token.as_str());
    assert_eq!(
        lookup(&added, unsafe { kSecAttrAccessible }),
        this_device_only
    );
    assert_eq!(
        names(&added),
        expected_names(&unsafe { [kSecAttrAccessible, kSecValueData] })
    );

    let matched = store.query(token.as_str(), Use::Match);
    assert_item(&matched, "dev.globalart.hail", true, token.as_str());
    assert_eq!(names(&matched), expected_names(&[]));

    let copied = store.copy_query(&token);
    assert_item(&copied, "dev.globalart.hail", true, token.as_str());
    assert_eq!(
        names(&copied),
        expected_names(&unsafe { [kSecReturnData, kSecMatchLimit] })
    );

    let changed = protected_value(&data);
    assert_eq!(
        lookup(&changed, unsafe { kSecAttrAccessible }),
        this_device_only
    );
}

#[test]
fn the_login_keychain_uses_the_development_service_only() {
    let token = account("1");
    let store = login_store();
    assert!(matches!(store.location, Location::Login));
    for pairs in [
        store.query(token.as_str(), Use::Match),
        store.copy_query(&token),
        store.add_attributes(&token, &WipedData::copy_from(b"value").unwrap()),
    ] {
        assert_item(&pairs, "dev.globalart.hail.dev", false, token.as_str());
    }
}

#[test]
fn the_probe_leaves_stored_secrets_alone() {
    let keychain = TempKeychain::new();
    let store = keychain.store();
    let token = key("token");
    store.save(&token, &Secret::new("secret")).unwrap();
    store.probe().unwrap();
    store.probe().unwrap();
    assert_eq!(store.load(&token).unwrap().unwrap().expose(), "secret");
}

#[test]
fn a_file_keychain_keeps_the_contract() {
    let keychain = TempKeychain::new();
    check_contract(&keychain.store(), "keychain");
}

#[test]
fn saving_keeps_one_item_per_key() {
    let keychain = TempKeychain::new();
    let store = keychain.store();
    let token = key("token");
    for round in ["one", "two", "three"] {
        store.save(&token, &Secret::new(round)).unwrap();
    }
    let mut query = store.query(account("token").as_str(), Use::Match);
    query.push((
        constant(unsafe { kSecReturnAttributes }),
        CFBoolean::true_value().into_CFType(),
    ));
    query.push((
        constant(unsafe { kSecMatchLimit }),
        constant(unsafe { kSecMatchLimitAll }).into_CFType(),
    ));
    let query = CFDictionary::from_CFType_pairs(&query);
    let mut found: CFTypeRef = ptr::null();
    let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) };
    assert_eq!(status, ERR_SUCCESS);
    let found =
        unsafe { core_foundation::array::CFArray::<CFType>::wrap_under_create_rule(found as _) };
    assert_eq!(found.len(), 1);
    assert_eq!(store.load(&token).unwrap().unwrap().expose(), "three");
}

#[test]
fn bytes_that_are_not_utf8_are_an_error_and_not_a_lossy_secret() {
    let keychain = TempKeychain::new();
    let store = keychain.store();
    let token = key("token");
    let data = WipedData::copy_from(&[b'a', 0xff, b'b']).unwrap();
    let attributes =
        CFDictionary::from_CFType_pairs(&store.add_attributes(&account("token"), &data));
    assert_eq!(
        unsafe { SecItemAdd(attributes.as_concrete_TypeRef(), ptr::null_mut()) },
        ERR_SUCCESS
    );
    assert_eq!(
        store.load(&token).unwrap_err(),
        SecretStoreError::Failed("the stored secret is not UTF-8")
    );
    store.delete(&token).unwrap();
}

#[test]
#[ignore = "locking a file keychain blocks without a desktop session, as on a hosted CI runner; on a Mac with a screen run: cargo test -p hail-core --lib -- --ignored a_locked_keychain_is_reported_as_locked"]
fn a_locked_keychain_is_reported_as_locked() {
    let keychain = TempKeychain::new();
    let store = keychain.store();
    let token = key("token");
    store.save(&token, &Secret::new("secret")).unwrap();
    let _no_prompts = SecKeychain::disable_user_interaction().unwrap();
    assert_eq!(
        unsafe { SecKeychainLock(keychain.keychain.as_concrete_TypeRef()) },
        ERR_SUCCESS
    );
    assert_eq!(store.load(&token).unwrap_err(), SecretStoreError::Locked);
}

#[test]
fn status_codes_map_to_typed_errors() {
    assert_eq!(
        status_error(ERR_MISSING_ENTITLEMENT),
        SecretStoreError::Unavailable(StoreUnavailable::MissingEntitlement)
    );
    for status in [ERR_NOT_AVAILABLE, ERR_NO_SUCH_KEYCHAIN] {
        assert_eq!(
            status_error(status),
            SecretStoreError::Unavailable(StoreUnavailable::NoKeychain)
        );
    }
    assert_eq!(
        status_error(ERR_INTERACTION_NOT_ALLOWED),
        SecretStoreError::Locked
    );
    for status in [ERR_AUTH_FAILED, ERR_USER_CANCELED, ERR_NO_ACCESS_FOR_ITEM] {
        assert_eq!(status_error(status), SecretStoreError::Denied);
    }
    assert_eq!(status_error(-4), SecretStoreError::Status(-4));
}

fn legacy_keychains_hold(service: &str, account: &Account) -> bool {
    let query = CFDictionary::from_CFType_pairs(&[
        (
            constant(unsafe { kSecClass }),
            constant(unsafe { kSecClassGenericPassword }).into_CFType(),
        ),
        (
            constant(unsafe { kSecAttrService }),
            CFString::new(service).into_CFType(),
        ),
        (
            constant(unsafe { kSecAttrAccount }),
            CFString::new(account.as_str()).into_CFType(),
        ),
    ]);
    let mut found: CFTypeRef = ptr::null();
    let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) };
    if !found.is_null() {
        drop(unsafe { CFType::wrap_under_create_rule(found) });
    }
    status == ERR_SUCCESS
}

#[test]
fn an_unsigned_binary_gets_an_ephemeral_store_and_writes_no_keychain() {
    let subject = format!("unsigned-{}", std::process::id());
    let token = key(&subject);
    let missing = SecretStoreError::Unavailable(StoreUnavailable::MissingEntitlement);
    let probed = data_protection();
    assert_eq!(probed.probe, Err(missing.clone()));
    assert_eq!(
        probed.store.save(&token, &Secret::new("secret")),
        Err(missing)
    );

    let (store, backend) = open_secret_store(SecretStoreChoice::Auto);
    assert_eq!(
        backend,
        Backend::Ephemeral {
            reason: StoreUnavailable::MissingEntitlement
        }
    );
    store.save(&token, &Secret::new("secret")).unwrap();
    assert_eq!(store.load(&token).unwrap().unwrap().expose(), "secret");
    for service in [SERVICE, LOGIN_KEYCHAIN_SERVICE] {
        assert!(!legacy_keychains_hold(service, &account(&subject)));
    }
}

#[test]
fn the_keychain_copy_of_a_value_is_wiped_on_drop() {
    let wiped = WipedData::copy_from(b"secret").unwrap();
    let alias = wiped.0.clone();
    assert_eq!(alias.bytes(), b"secret");
    drop(wiped);
    assert_eq!(alias.bytes(), &[0; 6]);
}

#[test]
#[ignore = "needs a binary signed with a keychain-access-groups entitlement and HAIL_TEST_KEYCHAIN=1"]
fn the_data_protection_keychain_keeps_the_contract_on_a_signed_build() {
    assert_eq!(
        std::env::var("HAIL_TEST_KEYCHAIN").as_deref(),
        Ok("1"),
        "set HAIL_TEST_KEYCHAIN=1 to run this test against the data protection keychain"
    );
    let probed = data_protection();
    assert_eq!(probed.probe, Ok(()));
    let store = KeychainStore::new(TEST_SERVICE, Location::DataProtection);
    check_contract(&store, "manual");
    let token = key("manual-attributes");
    store.save(&token, &Secret::new("secret")).unwrap();
    let mut query = store.query(account("manual-attributes").as_str(), Use::Match);
    query.push((
        constant(unsafe { kSecReturnAttributes }),
        CFBoolean::true_value().into_CFType(),
    ));
    let query = CFDictionary::from_CFType_pairs(&query);
    let mut found: CFTypeRef = ptr::null();
    let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) };
    assert_eq!(status, ERR_SUCCESS);
    let attributes =
        unsafe { CFDictionary::<CFString, CFType>::wrap_under_create_rule(found as _) };
    let accessible = attributes
        .find(constant(unsafe { kSecAttrAccessible }))
        .map(|value| value.clone());
    store.delete(&token).unwrap();
    assert_eq!(
        accessible,
        Some(constant(unsafe { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly }).into_CFType())
    );
}

#[test]
#[ignore = "needs an unlocked login keychain in a desktop session and HAIL_TEST_LOGIN_KEYCHAIN=1"]
fn the_login_keychain_keeps_the_contract() {
    assert_eq!(
        std::env::var("HAIL_TEST_LOGIN_KEYCHAIN").as_deref(),
        Ok("1"),
        "set HAIL_TEST_LOGIN_KEYCHAIN=1 to run this test against the login keychain"
    );
    check_contract(&KeychainStore::new(TEST_SERVICE, Location::Login), "login");
    let issuer: Issuer = "https://login.contract.test".parse().unwrap();
    let refresh = Account::of(&SecretKey::new(SecretKind::RefreshToken, &issuer)).unwrap();
    assert!(!legacy_keychains_hold(TEST_SERVICE, &refresh));
}
