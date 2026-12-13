use std::ptr;
use std::sync::Arc;

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFIndex, CFTypeRef, OSStatus, kCFAllocatorDefault};
use core_foundation_sys::data::{
    CFDataAppendBytes, CFDataCreateMutable, CFDataGetLength, CFDataGetMutableBytePtr, CFDataRef,
    CFMutableDataRef,
};
use core_foundation_sys::string::CFStringRef;
use hail_proto::Secret;
use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
use security_framework_sys::item::{
    kSecAttrAccessGroup, kSecAttrAccount, kSecAttrService, kSecAttrSynchronizable, kSecClass,
    kSecClassGenericPassword, kSecMatchLimit, kSecReturnData, kSecUseDataProtectionKeychain,
    kSecValueData,
};
use security_framework_sys::keychain_item::{
    SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate,
};
use zeroize::{Zeroize, Zeroizing};

use super::SERVICE;
use super::account::Account;
#[cfg(target_os = "macos")]
use super::entitlement::own_access_group;
use super::open::{Backend, Probed};
use super::text::into_secret;
use crate::auth::{SecretKey, SecretStore, SecretStoreError, StoreUnavailable};

#[cfg(target_os = "macos")]
const LOGIN_KEYCHAIN_SERVICE: &str = "dev.globalart.hail.dev";
const ERR_SUCCESS: OSStatus = 0;
const ERR_USER_CANCELED: OSStatus = -128;
const ERR_NOT_AVAILABLE: OSStatus = -25291;
const ERR_AUTH_FAILED: OSStatus = -25293;
const ERR_NO_SUCH_KEYCHAIN: OSStatus = -25294;
const ERR_DUPLICATE_ITEM: OSStatus = -25299;
const ERR_ITEM_NOT_FOUND: OSStatus = -25300;
const ERR_INTERACTION_NOT_ALLOWED: OSStatus = -25308;
const ERR_NO_ACCESS_FOR_ITEM: OSStatus = -25243;
const ERR_MISSING_ENTITLEMENT: OSStatus = -34018;
const SAVE_ATTEMPTS: usize = 3;
const PROBE_ACCOUNT: &str = ".availability-probe";

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecAttrAccessible: CFStringRef;
    static kSecMatchLimitOne: CFStringRef;
}

pub(crate) enum Location {
    DataProtection,
    #[cfg(target_os = "macos")]
    Login,
    #[cfg(all(test, target_os = "macos"))]
    File(security_framework::os::macos::keychain::SecKeychain),
}

pub(crate) struct KeychainStore {
    service: String,
    location: Location,
    group: Option<String>,
}

#[derive(Clone, Copy)]
enum Use {
    Add,
    Match,
}

pub(crate) fn data_protection() -> Probed {
    let store = data_protection_store();
    let probe = store.probe();
    Probed {
        store: Arc::new(store),
        backend: Backend::DataProtectionKeychain,
        probe,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn login() -> Arc<dyn SecretStore> {
    Arc::new(login_store())
}

#[cfg(target_os = "macos")]
fn data_protection_store() -> KeychainStore {
    data_protection_store_in(own_access_group)
}

#[cfg(target_os = "ios")]
fn data_protection_store() -> KeychainStore {
    data_protection_store_in(application_identifier_group)
}

#[cfg(any(target_os = "ios", test))]
fn application_identifier_group() -> Option<String> {
    None
}

fn data_protection_store_in(group: impl FnOnce() -> Option<String>) -> KeychainStore {
    KeychainStore::new(SERVICE, Location::DataProtection).in_group(group())
}

#[cfg(target_os = "macos")]
fn login_store() -> KeychainStore {
    KeychainStore::new(LOGIN_KEYCHAIN_SERVICE, Location::Login)
}

impl KeychainStore {
    pub(crate) fn new(service: &str, location: Location) -> KeychainStore {
        KeychainStore {
            service: service.to_owned(),
            location,
            group: None,
        }
    }

    fn in_group(self, group: Option<String>) -> KeychainStore {
        KeychainStore { group, ..self }
    }

    fn probe(&self) -> Result<(), SecretStoreError> {
        let query = CFDictionary::from_CFType_pairs(&self.query(PROBE_ACCOUNT, Use::Match));
        match unsafe { SecItemDelete(query.as_concrete_TypeRef()) } {
            ERR_SUCCESS | ERR_ITEM_NOT_FOUND => Ok(()),
            other => Err(status_error(other)),
        }
    }

    fn query(&self, account: &str, usage: Use) -> Vec<(CFString, CFType)> {
        let mut pairs = vec![
            (
                constant(unsafe { kSecClass }),
                constant(unsafe { kSecClassGenericPassword }).into_CFType(),
            ),
            (
                constant(unsafe { kSecAttrService }),
                CFString::new(&self.service).into_CFType(),
            ),
            (
                constant(unsafe { kSecAttrAccount }),
                CFString::new(account).into_CFType(),
            ),
            (
                constant(unsafe { kSecAttrSynchronizable }),
                CFBoolean::false_value().into_CFType(),
            ),
            (
                constant(unsafe { kSecUseDataProtectionKeychain }),
                CFBoolean::from(matches!(self.location, Location::DataProtection)).into_CFType(),
            ),
        ];
        pairs.extend(self.access_group());
        pairs.extend(self.file_location(usage));
        pairs
    }

    fn access_group(&self) -> Option<(CFString, CFType)> {
        if !matches!(self.location, Location::DataProtection) {
            return None;
        }
        let group = self.group.as_deref()?;
        Some((
            constant(unsafe { kSecAttrAccessGroup }),
            CFString::new(group).into_CFType(),
        ))
    }

    #[cfg(not(all(test, target_os = "macos")))]
    fn file_location(&self, _: Use) -> Option<(CFString, CFType)> {
        None
    }

    #[cfg(all(test, target_os = "macos"))]
    fn file_location(&self, usage: Use) -> Option<(CFString, CFType)> {
        use core_foundation::array::CFArray;
        use security_framework_sys::item::{kSecMatchSearchList, kSecUseKeychain};

        let Location::File(keychain) = &self.location else {
            return None;
        };
        Some(match usage {
            Use::Add => (constant(unsafe { kSecUseKeychain }), keychain.as_CFType()),
            Use::Match => (
                constant(unsafe { kSecMatchSearchList }),
                CFArray::from_CFTypes(std::slice::from_ref(keychain)).into_CFType(),
            ),
        })
    }

    fn add_attributes(&self, account: &Account, data: &WipedData) -> Vec<(CFString, CFType)> {
        let mut pairs = self.query(account.as_str(), Use::Add);
        pairs.extend(protected_value(data));
        pairs
    }

    fn copy_query(&self, account: &Account) -> Vec<(CFString, CFType)> {
        let mut query = self.query(account.as_str(), Use::Match);
        query.push((
            constant(unsafe { kSecReturnData }),
            CFBoolean::true_value().into_CFType(),
        ));
        query.push((
            constant(unsafe { kSecMatchLimit }),
            constant(unsafe { kSecMatchLimitOne }).into_CFType(),
        ));
        query
    }
}

impl SecretStore for KeychainStore {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        let account = Account::of(key)?;
        let query = CFDictionary::from_CFType_pairs(&self.copy_query(&account));
        let mut found: CFTypeRef = ptr::null();
        let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) };
        let found = (!found.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(found) });
        match status {
            ERR_SUCCESS => {}
            ERR_ITEM_NOT_FOUND => return Ok(None),
            other => return Err(status_error(other)),
        }
        let data = found
            .ok_or(SecretStoreError::Failed("the keychain returned no data"))?
            .downcast_into::<CFData>()
            .ok_or(SecretStoreError::Failed(
                "the keychain returned an unexpected type",
            ))?;
        let mut buffer = Zeroizing::new(data.bytes().to_vec());
        into_secret(&mut buffer).map(Some)
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        let account = Account::of(key)?;
        let data = WipedData::copy_from(value.expose().as_bytes())?;
        for _ in 0..SAVE_ATTEMPTS {
            let attributes = CFDictionary::from_CFType_pairs(&self.add_attributes(&account, &data));
            match unsafe { SecItemAdd(attributes.as_concrete_TypeRef(), ptr::null_mut()) } {
                ERR_SUCCESS => return Ok(()),
                ERR_DUPLICATE_ITEM => {}
                other => return Err(status_error(other)),
            }
            let query = CFDictionary::from_CFType_pairs(&self.query(account.as_str(), Use::Match));
            let changes = CFDictionary::from_CFType_pairs(&protected_value(&data));
            match unsafe {
                SecItemUpdate(query.as_concrete_TypeRef(), changes.as_concrete_TypeRef())
            } {
                ERR_SUCCESS => return Ok(()),
                ERR_ITEM_NOT_FOUND => {}
                other => return Err(status_error(other)),
            }
        }
        Err(SecretStoreError::Failed(
            "the keychain item kept changing during the update",
        ))
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        let account = Account::of(key)?;
        let query = CFDictionary::from_CFType_pairs(&self.query(account.as_str(), Use::Match));
        match unsafe { SecItemDelete(query.as_concrete_TypeRef()) } {
            ERR_SUCCESS | ERR_ITEM_NOT_FOUND => Ok(()),
            other => Err(status_error(other)),
        }
    }
}

fn protected_value(data: &WipedData) -> Vec<(CFString, CFType)> {
    vec![
        (
            constant(unsafe { kSecAttrAccessible }),
            constant(unsafe { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly }).into_CFType(),
        ),
        (constant(unsafe { kSecValueData }), data.0.as_CFType()),
    ]
}

fn constant(value: CFStringRef) -> CFString {
    unsafe { CFString::wrap_under_get_rule(value) }
}

fn status_error(status: OSStatus) -> SecretStoreError {
    match status {
        ERR_MISSING_ENTITLEMENT => {
            SecretStoreError::Unavailable(StoreUnavailable::MissingEntitlement)
        }
        ERR_NOT_AVAILABLE | ERR_NO_SUCH_KEYCHAIN => {
            SecretStoreError::Unavailable(StoreUnavailable::NoKeychain)
        }
        ERR_INTERACTION_NOT_ALLOWED => SecretStoreError::Locked,
        ERR_USER_CANCELED | ERR_AUTH_FAILED | ERR_NO_ACCESS_FOR_ITEM => SecretStoreError::Denied,
        other => SecretStoreError::Status(other),
    }
}

struct WipedData(CFData);

impl WipedData {
    fn copy_from(bytes: &[u8]) -> Result<WipedData, SecretStoreError> {
        let length = CFIndex::try_from(bytes.len())
            .map_err(|_| SecretStoreError::Failed("the secret is too large"))?;
        let raw = unsafe { CFDataCreateMutable(kCFAllocatorDefault, 0) };
        if raw.is_null() {
            return Err(SecretStoreError::Failed("cannot allocate keychain data"));
        }
        let data = WipedData(unsafe { CFData::wrap_under_create_rule(raw as CFDataRef) });
        unsafe { CFDataAppendBytes(raw, bytes.as_ptr(), length) };
        if data.0.len() != length {
            return Err(SecretStoreError::Failed("cannot allocate keychain data"));
        }
        Ok(data)
    }
}

impl Drop for WipedData {
    fn drop(&mut self) {
        let raw = self.0.as_concrete_TypeRef() as CFMutableDataRef;
        let length = unsafe { CFDataGetLength(raw) };
        let bytes = unsafe { CFDataGetMutableBytePtr(raw) };
        if let Ok(length) = usize::try_from(length)
            && length > 0
            && !bytes.is_null()
        {
            unsafe { std::slice::from_raw_parts_mut(bytes, length) }.zeroize();
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "keychain_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "macos"))]
#[path = "keychain_group_tests.rs"]
mod group_tests;
