use hail_proto::discovery::Issuer;
use security_framework_sys::item::kSecReturnAttributes;

use super::*;
use crate::secrets::testing::check_contract;

#[test]
#[ignore = "needs an iOS simulator, a test binary linked with an application-identifier entitlement and HAIL_TEST_KEYCHAIN=1; see apps/ios/README.md"]
fn the_ios_store_keeps_the_contract_in_the_default_group_of_the_signature() {
    assert_eq!(
        std::env::var("HAIL_TEST_KEYCHAIN").as_deref(),
        Ok("1"),
        "set HAIL_TEST_KEYCHAIN=1 to run this test against the data protection keychain"
    );
    let store = data_protection_store();
    assert_eq!(store.group, None);
    let probed = data_protection();
    assert_eq!(probed.backend, Backend::DataProtectionKeychain);
    assert_eq!(probed.probe, Ok(()));
    check_contract(probed.store.as_ref(), "ios");

    let issuer: Issuer = "https://ios.attributes.test".parse().unwrap();
    let key = SecretKey::sip_password(&issuer, "1");
    store.save(&key, &Secret::new("secret")).unwrap();
    let mut query = store.query(Account::of(&key).unwrap().as_str(), Use::Match);
    query.push((
        constant(unsafe { kSecReturnAttributes }),
        CFBoolean::true_value().into_CFType(),
    ));
    let query = CFDictionary::from_CFType_pairs(&query);
    let mut found: CFTypeRef = ptr::null();
    let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) };
    store.delete(&key).unwrap();
    assert_eq!(status, ERR_SUCCESS);
    let attributes =
        unsafe { CFDictionary::<CFString, CFType>::wrap_under_create_rule(found as _) };
    assert_eq!(
        attributes
            .find(constant(unsafe { kSecAttrAccessible }))
            .map(|value| value.clone()),
        Some(constant(unsafe { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly }).into_CFType())
    );
}
