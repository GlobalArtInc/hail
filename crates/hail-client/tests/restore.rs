mod support;

use std::sync::Arc;

use hail_client::ErrorCode;
use hail_client::wire::{
    AccountKind, AccountStatusWire, ManualPolicyWire, Mirror, ServerWire, SessionKind,
};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_core::secrets::Backend;
use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use serde_json::{Value, json};

use support::server::{
    Discovery, LINE_AOR, LINE_AUTH_USER, LINE_ID, LINE_PASSWORD, REFRESH_TOKEN, remember_issuer,
    store_with_token,
};
use support::{Rig, TempDir, request, until};

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_session_is_restored_at_start_with_its_lines_and_policy() {
    let server = Discovery::start(None).await;
    let dir = TempDir::new();
    remember_issuer(dir.path(), &server.issuer).await;
    let rig = Rig::new(
        dir.path(),
        store_with_token(&server.issuer),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    let state = until(&mut stream, &mut mirror, |state| {
        state.manual_policy == ManualPolicyWire::Allow
            && state.accounts.iter().any(|account| {
                account.kind == AccountKind::Provisioned
                    && account.status == AccountStatusWire::Registered
            })
    })
    .await;
    assert_eq!(state.session.kind, SessionKind::SignedIn);
    assert!(!state.session.revoked);
    assert!(state.session.reachable);
    assert_eq!(
        state.session.server,
        Some(ServerWire {
            domain: "127.0.0.1".to_owned(),
            name: "Fake Org".to_owned(),
            dev_mode: true,
        })
    );
    let line = &state.accounts[0];
    assert_eq!(line.id, LINE_ID);
    assert_eq!(line.address, LINE_AOR);
    assert_eq!(line.auth_user.as_deref(), Some(LINE_AUTH_USER));
    assert!(line.manual.is_none());
    let registered = rig.port.registered.lock().unwrap().clone();
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0].1, LINE_AOR);
    assert!(
        !rig.port.configs.lock().unwrap()[0].contains(LINE_PASSWORD),
        "the line password reached a printed engine config"
    );
    assert_eq!(server.hits(), 1);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_stored_token_the_client_runs_without_a_session() {
    let server = Discovery::start(None).await;
    let dir = TempDir::new();
    remember_issuer(dir.path(), &server.issuer).await;
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    let state = until(&mut stream, &mut mirror, |state| {
        state.session.kind == SessionKind::None && state.manual_policy == ManualPolicyWire::Allow
    })
    .await;
    assert_eq!(state.session.server, None);
    assert_eq!(server.hits(), 0);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_or_changed_server_keeps_manual_accounts_closed() {
    for changed in [false, true] {
        let server = Discovery::start(changed.then_some("http://127.0.0.1:9")).await;
        let issuer = if changed {
            server.issuer.clone()
        } else {
            let gone = Discovery::start(None).await;
            let issuer = gone.issuer.clone();
            drop(gone);
            issuer
        };
        let dir = TempDir::new();
        remember_issuer(dir.path(), &issuer).await;
        let rig = Rig::new(dir.path(), store_with_token(&issuer), Backend::Memory);
        let client = rig.start().await;
        let mut stream = client.subscribe().await.unwrap();
        let mut mirror = Mirror::new();
        let state = until(&mut stream, &mut mirror, |state| !state.session.reachable).await;
        assert_eq!(state.session.kind, SessionKind::SignedIn);
        assert_eq!(state.session.server, None);
        assert_eq!(state.manual_policy, ManualPolicyWire::Deny);
        assert_eq!(server.hits(), usize::from(changed));
        client.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_to_another_server_does_not_restore_the_session() {
    let other = Discovery::start(None).await;
    let server = Discovery::redirecting_to(&other.issuer).await;
    let dir = TempDir::new();
    remember_issuer(dir.path(), &server.issuer).await;
    let store = store_with_token(&server.issuer);
    let other_issuer: Issuer = other.issuer.parse().unwrap();
    store
        .save(
            &SecretKey::new(SecretKind::RefreshToken, &other_issuer),
            &Secret::new(REFRESH_TOKEN),
        )
        .unwrap();
    let rig = Rig::new(dir.path(), store, Backend::Memory);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    let state = until(&mut stream, &mut mirror, |state| !state.session.reachable).await;
    assert_eq!(state.session.kind, SessionKind::SignedIn);
    assert_eq!(state.session.server, None);
    assert_eq!(state.manual_policy, ManualPolicyWire::Deny);
    assert_eq!((server.hits(), other.hits()), (1, 1));
    assert!(rig.port.registered.lock().unwrap().is_empty());
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_restores_a_session_whose_server_was_down_at_start() {
    let server = Discovery::start(None).await;
    server.set_down(true);
    let dir = TempDir::new();
    remember_issuer(dir.path(), &server.issuer).await;
    let rig = Rig::new(
        dir.path(),
        store_with_token(&server.issuer),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| !state.session.reachable).await;
    let retry = || request(json!({ "cmd": "accounts_retry" }));
    assert_eq!(client.execute(retry()).await, Err(ErrorCode::Failed));
    assert_eq!(server.hits(), 2);
    server.set_down(false);
    assert_eq!(client.execute(retry()).await, Ok(Value::Null));
    let state = until(&mut stream, &mut mirror, |state| {
        state.accounts.iter().any(|account| {
            account.kind == AccountKind::Provisioned
                && account.status == AccountStatusWire::Registered
        })
    })
    .await;
    assert!(state.session.reachable);
    assert!(state.session.server.is_some());
    assert_eq!(state.manual_policy, ManualPolicyWire::Allow);
    assert_eq!(server.hits(), 3);
    client.shutdown().await;
}
