mod support;

use std::sync::Arc;

use hail_client::wire::{ManualPolicyWire, Mirror, ServerWire, SessionKind};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;

use support::server::{Discovery, remember_issuer, store_with_token};
use support::{Rig, TempDir, until};

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_session_is_restored_at_start() {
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
        state.session.server.is_some()
    })
    .await;
    assert_eq!(state.session.kind, SessionKind::SignedIn);
    assert!(!state.session.revoked);
    assert_eq!(
        state.session.server,
        Some(ServerWire {
            domain: "127.0.0.1".to_owned(),
            name: "Fake Org".to_owned(),
            dev_mode: true,
        })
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
