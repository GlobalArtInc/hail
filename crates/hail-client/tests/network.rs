mod support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_client::wire::{AccountKind, AccountStatusWire, Mirror};
use hail_core::network::WatchSettings;
use hail_core::secrets::Backend;

use support::server::{Discovery, remember_issuer, store_with_token};
use support::{Rig, TempDir, WAIT, until};

const SETTLE: Duration = Duration::from_millis(500);

async fn eventually(what: &str, check: impl Fn() -> bool) {
    tokio::time::timeout(WAIT, async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} did not happen"));
}

async fn signed_in(server: &Discovery, dir: &TempDir) -> (Rig, hail_client::Client) {
    remember_issuer(dir.path(), &server.issuer).await;
    let mut rig = Rig::new(
        dir.path(),
        store_with_token(&server.issuer),
        Backend::Memory,
    );
    rig.network.set(&["10.0.0.5", "2001:db8::5"]);
    rig.config.network = WatchSettings {
        poll: Duration::from_millis(20),
        debounce: Duration::from_millis(60),
    };
    rig.config.provisioning.retry_min = Duration::from_secs(120);
    rig.config.provisioning.retry_max = Duration::from_secs(120);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| {
        state.accounts.iter().any(|account| {
            account.kind == AccountKind::Provisioned
                && account.status == AccountStatusWire::Registered
        })
    })
    .await;
    tokio::time::sleep(SETTLE).await;
    (rig, client)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_network_change_reaches_the_engine_the_pool_and_the_profile_sync_once() {
    let server = Discovery::start(None).await;
    let dir = TempDir::new();
    let (rig, client) = signed_in(&server, &dir).await;
    let profiles = server.profiles();
    let connections = server.connections();
    assert_eq!(rig.port.network_changes.load(Ordering::SeqCst), 0);

    rig.network.set(&["2001:db8::5", "10.0.0.5"]);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(rig.port.network_changes.load(Ordering::SeqCst), 0);
    assert_eq!(server.profiles(), profiles);

    rig.network.set(&["192.168.1.20"]);
    eventually("the network change", || {
        rig.port.network_changes.load(Ordering::SeqCst) == 1 && server.profiles() == profiles + 1
    })
    .await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(rig.port.network_changes.load(Ordering::SeqCst), 1);
    assert_eq!(server.profiles(), profiles + 1);
    assert_eq!(
        server.connections(),
        connections + 2,
        "the sync did not open a fresh connection next to the reopened event stream"
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_engine_is_asked_again() {
    let server = Discovery::start(None).await;
    let dir = TempDir::new();
    let (rig, client) = signed_in(&server, &dir).await;
    rig.port.network_busy.store(2, Ordering::SeqCst);
    rig.network.set(&["192.168.1.20"]);
    eventually("the engine takes the change", || {
        rig.port.network_changes.load(Ordering::SeqCst) == 3
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(rig.port.network_changes.load(Ordering::SeqCst), 3);
    client.shutdown().await;
}
