use hail_proto::discovery::Issuer;

use super::*;

const GROUP: &str = "ABCDE12345.dev.globalart.hail";

fn token() -> Account {
    let issuer: Issuer = "https://hail.example.com".parse().unwrap();
    Account::of(&SecretKey::sip_password(&issuer, "1")).unwrap()
}

fn group_in(pairs: &[(CFString, CFType)]) -> Option<CFType> {
    let name = constant(unsafe { kSecAttrAccessGroup });
    pairs
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.clone())
}

fn queries(store: &KeychainStore) -> Vec<Vec<(CFString, CFType)>> {
    let token = token();
    vec![
        store.query(token.as_str(), Use::Match),
        store.query(token.as_str(), Use::Add),
        store.copy_query(&token),
        store.add_attributes(&token, &WipedData::copy_from(b"value").unwrap()),
    ]
}

#[test]
fn every_data_protection_query_names_the_access_group_of_the_signature() {
    let store = data_protection_store_in(|| Some(GROUP.to_owned()));
    for pairs in queries(&store) {
        assert_eq!(group_in(&pairs), Some(CFString::new(GROUP).into_CFType()));
    }
}

#[test]
fn on_ios_no_group_is_named_so_the_application_identifier_group_applies() {
    let store = data_protection_store_in(application_identifier_group);
    assert!(matches!(store.location, Location::DataProtection));
    for pairs in queries(&store) {
        assert_eq!(group_in(&pairs), None);
    }
}

#[test]
fn without_the_entitlement_or_outside_the_data_protection_keychain_no_group_is_named() {
    for store in [
        data_protection_store(),
        data_protection_store_in(|| None),
        login_store().in_group(Some(GROUP.to_owned())),
    ] {
        for pairs in queries(&store) {
            assert_eq!(group_in(&pairs), None);
        }
    }
}
