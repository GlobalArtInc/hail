use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{self, Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use hail_proto::discovery::Issuer;

use super::*;
use crate::auth::SecretKind;
use crate::secrets::testing::check_contract;

const TEST_SERVICE: &str = "dev.globalart.hail.test";
const NO_BUS: &str = "unix:path=/nonexistent/hail-test-session-bus";

fn key() -> SecretKey {
    let issuer: Issuer = "https://hail.example.com".parse().unwrap();
    SecretKey::new(SecretKind::RefreshToken, &issuer)
}

#[test]
fn an_unreachable_session_bus_is_an_explicit_error() {
    let store = SecretServiceStore::new(TEST_SERVICE, Some(NO_BUS));
    let unavailable = SecretStoreError::Unavailable(StoreUnavailable::NoSessionBus);
    assert_eq!(store.probe(), Err(unavailable.clone()));
    assert_eq!(
        store.save(&key(), &Secret::new("secret")),
        Err(unavailable.clone())
    );
    assert_eq!(store.load(&key()).err(), Some(unavailable.clone()));
    assert_eq!(store.delete(&key()), Err(unavailable));
}

#[test]
fn a_missing_default_collection_is_unavailable() {
    assert_eq!(
        default_collection_error(ServiceError::NoResult),
        SecretStoreError::Unavailable(StoreUnavailable::NoDefaultCollection)
    );
    assert_eq!(
        default_collection_error(ServiceError::Unavailable),
        SecretStoreError::Unavailable(StoreUnavailable::NoSecretService)
    );
}

#[test]
fn service_errors_map_to_typed_errors() {
    let unavailable = SecretStoreError::Unavailable(StoreUnavailable::NoSecretService);
    assert_eq!(service_error(ServiceError::Unavailable), unavailable);
    assert_eq!(
        service_error(ServiceError::ZbusFdo(zbus::fdo::Error::ServiceUnknown(
            String::new()
        ))),
        unavailable
    );
    assert_eq!(
        service_error(ServiceError::ZbusFdo(zbus::fdo::Error::NameHasNoOwner(
            String::new()
        ))),
        unavailable
    );
    assert_eq!(
        service_error(ServiceError::Prompt),
        SecretStoreError::Denied
    );
    assert_eq!(
        service_error(ServiceError::Locked),
        SecretStoreError::Locked
    );
    assert_eq!(
        service_error(ServiceError::NoResult),
        SecretStoreError::Failed("the secret service returned no result")
    );
}

#[test]
fn any_bus_error_while_opening_a_session_means_no_secret_service() {
    let unavailable = SecretStoreError::Unavailable(StoreUnavailable::NoSecretService);
    let spawn = || zbus::Error::FDO(Box::new(zbus::fdo::Error::SpawnChildExited(String::new())));
    let no_reply = || zbus::fdo::Error::NoReply(String::new());
    assert_eq!(session_error(ServiceError::Zbus(spawn())), unavailable);
    assert_eq!(
        session_error(ServiceError::ZbusFdo(no_reply())),
        unavailable
    );
    assert_eq!(
        session_error(ServiceError::ZbusFdo(zbus::fdo::Error::AccessDenied(
            String::new()
        ))),
        unavailable
    );
    assert_eq!(session_error(ServiceError::Unavailable), unavailable);
    assert_eq!(
        session_error(ServiceError::Crypto("key")),
        SecretStoreError::Failed("the secret service encryption failed")
    );
    let failed = SecretStoreError::Failed("the secret service call failed");
    assert_eq!(service_error(ServiceError::Zbus(spawn())), failed);
    assert_eq!(service_error(ServiceError::ZbusFdo(no_reply())), failed);
}

#[test]
#[ignore = "needs dbus-daemon on PATH"]
fn a_secret_service_that_fails_to_start_is_unavailable() {
    let bus = Bus::start("/bin/false");
    let store = SecretServiceStore::new(TEST_SERVICE, Some(&bus.address));
    let unavailable = SecretStoreError::Unavailable(StoreUnavailable::NoSecretService);
    assert_eq!(store.probe(), Err(unavailable.clone()));
    assert_eq!(
        store.save(&key(), &Secret::new("secret")),
        Err(unavailable.clone())
    );
    assert_eq!(store.load(&key()).err(), Some(unavailable.clone()));
    assert_eq!(store.delete(&key()), Err(unavailable));
}

struct Bus {
    daemon: Child,
    dir: PathBuf,
    address: String,
}

impl Bus {
    fn start(exec: &str) -> Bus {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!("hail-bus-{}-{nanos}", process::id()));
        let services = dir.join("services");
        fs::create_dir_all(&services).unwrap();
        fs::write(
            services.join("org.freedesktop.secrets.service"),
            format!("[D-BUS Service]\nName=org.freedesktop.secrets\nExec={exec}\n"),
        )
        .unwrap();
        let config = dir.join("bus.conf");
        fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen>\
                 <servicedir>{}</servicedir><policy context=\"default\">\
                 <allow send_destination=\"*\"/><allow receive_sender=\"*\"/>\
                 <allow own=\"*\"/></policy></busconfig>",
                dir.join("bus").display(),
                services.display()
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Bus {
            daemon,
            dir,
            address: address.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        if let Err(error) = self.daemon.kill().and_then(|()| self.daemon.wait()) {
            eprintln!("dbus-daemon did not stop: {error}");
        }
        if let Err(error) = fs::remove_dir_all(&self.dir) {
            eprintln!("{} was not removed: {error}", self.dir.display());
        }
    }
}

#[test]
fn the_system_store_uses_the_release_service_and_opaque_attributes() {
    let store = session_store();
    assert_eq!(store.address, None);
    let account = Account::of(&key()).unwrap();
    assert_eq!(
        store.attributes(&account),
        HashMap::from([
            ("service", "dev.globalart.hail"),
            ("account", account.as_str()),
        ])
    );
}

#[test]
#[ignore = "needs a running Secret Service on the session bus and HAIL_TEST_SECRET_SERVICE=1"]
fn a_running_secret_service_keeps_the_contract() {
    assert_eq!(
        std::env::var("HAIL_TEST_SECRET_SERVICE").as_deref(),
        Ok("1"),
        "set HAIL_TEST_SECRET_SERVICE=1 to run this test against the session keyring"
    );
    assert_eq!(session().probe, Ok(()));
    let store = SecretServiceStore::new(TEST_SERVICE, None);
    check_contract(&store, "manual");
    let account = Account::of(&key()).unwrap();
    store.save(&key(), &Secret::new("one")).unwrap();
    store.save(&key(), &Secret::new("two")).unwrap();
    let items = store
        .with_collection(|collection| {
            Ok(collection.search_items(store.attributes(&account))?.len())
        })
        .unwrap();
    assert_eq!(items, 1);
    store
        .with_collection(|collection| {
            collection
                .create_item(
                    ITEM_LABEL,
                    store.attributes(&account),
                    &[b'a', 0xff, b'b'],
                    true,
                    CONTENT_TYPE,
                )
                .map(drop)
        })
        .unwrap();
    assert_eq!(
        store.load(&key()).err(),
        Some(SecretStoreError::Failed("the stored secret is not UTF-8"))
    );
    store.delete(&key()).unwrap();
    assert_eq!(store.load(&key()).err(), None);
}
