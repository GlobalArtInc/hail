use hail_proto::Secret;
use hail_proto::discovery::Issuer;

use crate::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};

fn loaded(store: &dyn SecretStore, key: &SecretKey) -> Option<String> {
    store
        .load(key)
        .unwrap()
        .map(|secret| secret.expose().to_owned())
}

pub(crate) fn check_contract(store: &dyn SecretStore, label: &str) {
    let issuer: Issuer = format!("https://{label}.contract.test").parse().unwrap();
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);
    let empty = SecretKey::new(SecretKind::DeviceId, &issuer);
    let neighbour = SecretKey::sip_password(&issuer, "neighbour");
    let first = "first \u{1f511} \u{0} end";

    store.save(&neighbour, &Secret::new("neighbour")).unwrap();
    assert_eq!(loaded(store, &key), None);
    store.delete(&key).unwrap();
    store.save(&key, &Secret::new(first)).unwrap();
    assert_eq!(loaded(store, &key).as_deref(), Some(first));

    store.save(&key, &Secret::new("second")).unwrap();
    assert_eq!(loaded(store, &key).as_deref(), Some("second"));
    assert_eq!(loaded(store, &neighbour).as_deref(), Some("neighbour"));

    assert_eq!(loaded(store, &empty), None);
    store.save(&empty, &Secret::new("")).unwrap();
    assert_eq!(loaded(store, &empty).as_deref(), Some(""));
    store.save(&empty, &Secret::new("filled")).unwrap();
    assert_eq!(loaded(store, &empty).as_deref(), Some("filled"));
    store.save(&empty, &Secret::new("")).unwrap();
    assert_eq!(loaded(store, &empty).as_deref(), Some(""));

    store.delete(&key).unwrap();
    assert_eq!(loaded(store, &key), None);
    store.delete(&key).unwrap();
    assert_eq!(loaded(store, &neighbour).as_deref(), Some("neighbour"));
    store.delete(&neighbour).unwrap();
    store.delete(&empty).unwrap();
    assert_eq!(loaded(store, &neighbour), None);
    assert_eq!(loaded(store, &empty), None);
}

#[test]
fn the_memory_store_keeps_the_contract() {
    check_contract(&MemorySecretStore::new(), "memory");
}
