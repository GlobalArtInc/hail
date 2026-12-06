mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_client::engine::EngineSignal;
use hail_client::wire::{
    AccountStatusWire, CoreStatus, Message, Mirror, SecretBackendWire, SessionKind,
};
use hail_client::{ErrorCode, Health};
use hail_core::auth::{MemorySecretStore, StoreUnavailable};
use hail_core::secrets::{Backend, SecretStoreChoice};
use serde_json::json;

use support::{Rig, TempDir, WAIT, manual_create, next, request, until};

const EPHEMERAL: Backend = Backend::Ephemeral {
    reason: StoreUnavailable::NoSessionBus,
};

#[tokio::test(flavor = "multi_thread")]
async fn the_first_message_is_a_snapshot_that_names_the_secret_store() {
    let dir = TempDir::new();
    let rig = Rig::new(dir.path(), Arc::new(MemorySecretStore::new()), EPHEMERAL);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let Message::Snapshot { rev, state } = next(&mut stream).await else {
        panic!("the stream did not start with a snapshot");
    };
    assert_eq!(rev, 1);
    assert_eq!(state.core.status, CoreStatus::Running);
    assert!(state.core.data_dir_ready);
    assert_eq!(state.secret_store.backend, SecretBackendWire::Ephemeral);
    assert_eq!(state.secret_store.reason.as_deref(), Some("no_session_bus"));
    assert_eq!(state.session.kind, SessionKind::None);
    assert_eq!(*rig.choices.lock().unwrap(), vec![SecretStoreChoice::Auto]);
    client.shutdown().await;
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn auto_without_an_entitled_keychain_is_ephemeral() {
    let dir = TempDir::new();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.deps.secret_store = hail_client::ClientDeps::system().secret_store;
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let Message::Snapshot { state, .. } = next(&mut stream).await else {
        panic!("the stream did not start with a snapshot");
    };
    assert_eq!(state.secret_store.backend, SecretBackendWire::Ephemeral);
    assert_eq!(
        state.secret_store.reason.as_deref(),
        Some("missing_entitlement")
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_client_finds_its_manual_account_and_starts_a_new_stream() {
    let dir = TempDir::new();
    let store = Arc::new(MemorySecretStore::new());
    let rig = Rig::new(dir.path(), Arc::clone(&store), Backend::Memory);
    let client = rig.start().await;
    let created = client.execute(manual_create("pass-1111")).await.unwrap();
    assert!(created["id"].is_string());
    assert!(!rig.port.stopped.load(Ordering::SeqCst));
    client.shutdown().await;
    assert!(rig.port.stopped.load(Ordering::SeqCst));
    assert_eq!(
        client
            .execute(request(json!({ "cmd": "core_status" })))
            .await,
        Err(ErrorCode::Stopping)
    );

    let again = Rig::new(dir.path(), store, Backend::Memory);
    let client = again.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    let first = next(&mut stream).await;
    assert_eq!(first.rev(), 1);
    mirror.apply(first);
    let state = until(&mut stream, &mut mirror, |state| {
        state
            .accounts
            .first()
            .is_some_and(|account| account.status == AccountStatusWire::Registered)
    })
    .await;
    assert_eq!(state.accounts[0].id, created["id"].as_str().unwrap());
    assert_eq!(state.accounts[0].address, "sip:alice@pbx.example");
    assert_eq!(again.port.registered.lock().unwrap().len(), 1);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_ends_the_stream_and_answers_every_request() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = Arc::new(rig.start().await);
    let mut stream = client.subscribe().await.unwrap();
    next(&mut stream).await;
    rig.port.hold.send_replace(true);
    let mut requests = Vec::new();
    for index in 0..24 {
        let client = Arc::clone(&client);
        requests.push(tokio::spawn(async move {
            if index == 0 {
                client.execute(manual_create("pass-2222")).await
            } else {
                client
                    .execute(request(json!({ "cmd": "core_status" })))
                    .await
            }
        }));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::time::timeout(WAIT, client.shutdown())
        .await
        .expect("the client did not stop");
    for answered in requests {
        let outcome = tokio::time::timeout(Duration::from_secs(2), answered)
            .await
            .expect("a request was left without an answer")
            .unwrap();
        assert!(
            matches!(outcome, Ok(_) | Err(ErrorCode::Stopping)),
            "{outcome:?}"
        );
    }
    let ended = tokio::time::timeout(WAIT, async { while stream.recv().await.is_some() {} }).await;
    assert!(ended.is_ok(), "the stream stayed open after the stop");
    assert_eq!(*client.health().borrow(), Health::Stopped);
    assert!(client.subscribe().await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_actor_stops_the_client_with_a_runtime_failure() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    next(&mut stream).await;
    rig.port.panic_events();
    let mut health = client.health();
    tokio::time::timeout(WAIT, health.wait_for(|health| *health == Health::Crashed))
        .await
        .expect("the client did not report the failure")
        .unwrap();
    assert_eq!(
        client
            .execute(request(json!({ "cmd": "core_status" })))
            .await,
        Err(ErrorCode::Failed)
    );
    let ended = tokio::time::timeout(WAIT, async { while stream.recv().await.is_some() {} }).await;
    assert!(ended.is_ok(), "the stream stayed open after the failure");
    assert!(!rig.port.stopped.load(Ordering::SeqCst));
    tokio::time::timeout(WAIT, client.shutdown())
        .await
        .expect("the client did not stop");
    assert!(rig.port.stopped.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_stops_on_its_own_marks_the_core_failed() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    rig.port.signal(EngineSignal::Stopped { requested: true });
    rig.port.signal(EngineSignal::Stopped { requested: false });
    let state = until(&mut stream, &mut mirror, |state| {
        state.core.status == CoreStatus::Failed
    })
    .await;
    assert_eq!(state.session.kind, SessionKind::None);
    assert_eq!(*client.health().borrow(), Health::Degraded);
    let status = client
        .execute(request(json!({ "cmd": "core_status" })))
        .await
        .unwrap();
    assert_eq!(status, json!({ "status": "failed", "dataDirReady": true }));
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_does_not_start_leaves_a_running_client_marked_failed() {
    let dir = TempDir::new();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.deps.engine = Arc::new(|_| Err(hail_sip::EngineError::AlreadyRunning));
    let client = rig.start().await;
    assert_eq!(*client.health().borrow(), Health::Degraded);
    let status = client
        .execute(request(json!({ "cmd": "core_status" })))
        .await
        .unwrap();
    assert_eq!(status, json!({ "status": "failed", "dataDirReady": true }));
    assert_eq!(
        client
            .execute(request(
                json!({ "cmd": "call_hangup", "args": { "callId": "1" } })
            ))
            .await,
        Err(ErrorCode::Unavailable)
    );
    client.shutdown().await;
}
