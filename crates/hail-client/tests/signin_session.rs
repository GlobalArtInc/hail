mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_client::wire::{AccountKind, ManualPolicyWire, Mirror, SessionKind, WireState};
use hail_client::{Client, ErrorCode, Subscription};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_core::secrets::Backend;
use hail_proto::discovery::Issuer;
use serde_json::Value;

use support::server::{LINE_ID, remember_issuer, store_with_token, stored_issuer};
use support::signin::{
    SigninServer, bare, code_reply, credentials_step, discover, has_registered_line, sign_in,
};
use support::{Rig, TempDir, settled, until};

struct Run {
    rig: Rig,
    client: Client,
    stream: Subscription,
    mirror: Mirror,
}

async fn run(dir: &TempDir, store: Arc<MemorySecretStore>, poll: Option<Duration>) -> Run {
    let mut rig = Rig::new(dir.path(), store, Backend::Memory);
    if let Some(poll) = poll {
        rig.config.provisioning.fallback_poll_interval = poll;
    }
    let client = rig.start().await;
    let stream = client.subscribe().await.unwrap();
    Run {
        rig,
        client,
        stream,
        mirror: Mirror::new(),
    }
}

fn secrets(store: &MemorySecretStore, issuer: &str) -> (bool, bool) {
    let issuer: Issuer = issuer.parse().unwrap();
    let token = store
        .load(&SecretKey::new(SecretKind::RefreshToken, &issuer))
        .unwrap();
    let password = store
        .load(&SecretKey::sip_password(&issuer, LINE_ID))
        .unwrap();
    (token.is_some(), password.is_some())
}

fn provisioned(state: &WireState) -> usize {
    state
        .accounts
        .iter()
        .filter(|account| account.kind == AccountKind::Provisioned)
        .count()
}

fn replies() -> Vec<(u16, Value, Option<u64>)> {
    vec![credentials_step(None), code_reply()]
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_out_wipes_the_lines_the_secrets_and_the_stored_session() {
    let server = SigninServer::start(replies()).await;
    let dir = TempDir::new();
    let mut run = run(&dir, Arc::new(MemorySecretStore::new()), None).await;
    settled(&mut run.stream, &mut run.mirror).await;
    sign_in(
        &run.client,
        &mut run.stream,
        &mut run.mirror,
        server.issuer(),
    )
    .await;
    assert_eq!(secrets(&run.rig.store, server.issuer()), (true, true));

    assert_eq!(
        run.client.execute(bare("session_sign_out")).await,
        Ok(Value::Null)
    );
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.session.kind == SessionKind::PersonalOnly
    })
    .await;
    assert_eq!(state.session.server, None);
    assert_eq!(provisioned(&state), 0);
    assert_eq!(state.manual_policy, ManualPolicyWire::Allow);
    assert_eq!(secrets(&run.rig.store, server.issuer()), (false, false));
    assert_eq!(server.fake.revokes.load(Ordering::SeqCst), 1);
    assert!(run.rig.port.registered.lock().unwrap().is_empty());
    assert_eq!(
        run.client.execute(bare("session_sign_out")).await,
        Err(ErrorCode::NotSignedIn)
    );
    run.client.shutdown().await;
    assert_eq!(stored_issuer(dir.path()).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revocation_while_running_wipes_and_waits_for_an_acknowledgement() {
    let server = SigninServer::start(replies()).await;
    let dir = TempDir::new();
    let poll = Some(Duration::from_millis(200));
    let mut run = run(&dir, Arc::new(MemorySecretStore::new()), poll).await;
    settled(&mut run.stream, &mut run.mirror).await;
    sign_in(
        &run.client,
        &mut run.stream,
        &mut run.mirror,
        server.issuer(),
    )
    .await;

    server.fake.revoked.store(true, Ordering::SeqCst);
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.session.revoked
    })
    .await;
    assert_eq!(state.session.kind, SessionKind::SignedIn);
    assert_eq!(state.session.server.as_ref().unwrap().domain, "127.0.0.1");
    assert_eq!(provisioned(&state), 0);
    assert_eq!(secrets(&run.rig.store, server.issuer()), (false, false));
    assert!(run.rig.port.registered.lock().unwrap().is_empty());
    assert_eq!(
        run.client.execute(bare("accounts_retry")).await,
        Ok(Value::Null)
    );
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Err(ErrorCode::Refused)
    );

    assert_eq!(
        run.client.execute(bare("session_ack_revoked")).await,
        Ok(Value::Null)
    );
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.session.kind == SessionKind::PersonalOnly
    })
    .await;
    assert!(!state.session.revoked);
    assert_eq!(state.manual_policy, ManualPolicyWire::Allow);
    assert_eq!(
        run.client.execute(bare("session_ack_revoked")).await,
        Err(ErrorCode::Refused)
    );
    run.client.shutdown().await;
    assert_eq!(stored_issuer(dir.path()).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_restores_the_session_a_sign_in_stored() {
    let server = SigninServer::start(replies()).await;
    let dir = TempDir::new();
    let store = Arc::new(MemorySecretStore::new());
    let mut first = run(&dir, Arc::clone(&store), None).await;
    settled(&mut first.stream, &mut first.mirror).await;
    sign_in(
        &first.client,
        &mut first.stream,
        &mut first.mirror,
        server.issuer(),
    )
    .await;
    first.client.shutdown().await;

    let mut second = run(&dir, store, None).await;
    let state = until(&mut second.stream, &mut second.mirror, |state| {
        state.session.server.is_some() && has_registered_line(state)
    })
    .await;
    assert_eq!(state.session.kind, SessionKind::SignedIn);
    assert!(state.session.reachable);
    assert_eq!(state.manual_policy, ManualPolicyWire::Allow);
    second.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn skip_and_sign_out_follow_the_session_kind() {
    let dir = TempDir::new();
    let mut fresh = run(&dir, Arc::new(MemorySecretStore::new()), None).await;
    settled(&mut fresh.stream, &mut fresh.mirror).await;
    assert_eq!(
        fresh.client.execute(bare("session_sign_out")).await,
        Err(ErrorCode::NotSignedIn)
    );
    assert_eq!(
        fresh.client.execute(bare("signin_skip")).await,
        Ok(Value::Null)
    );
    let state = until(&mut fresh.stream, &mut fresh.mirror, |state| {
        state.session.kind == SessionKind::PersonalOnly
    })
    .await;
    assert_eq!(state.manual_policy, ManualPolicyWire::Allow);
    fresh.client.shutdown().await;

    let gone = SigninServer::start(Vec::new()).await;
    let issuer = gone.issuer().to_owned();
    drop(gone);
    let dir = TempDir::new();
    remember_issuer(dir.path(), &issuer).await;
    let store = store_with_token(&issuer);
    let mut stale = run(&dir, Arc::clone(&store), None).await;
    until(&mut stale.stream, &mut stale.mirror, |state| {
        !state.session.reachable
    })
    .await;
    assert_eq!(
        stale.client.execute(bare("signin_skip")).await,
        Err(ErrorCode::Refused)
    );
    assert_eq!(
        stale.client.execute(bare("session_sign_out")).await,
        Ok(Value::Null)
    );
    let state = until(&mut stale.stream, &mut stale.mirror, |state| {
        state.session.kind == SessionKind::PersonalOnly
            && state.manual_policy == ManualPolicyWire::Allow
    })
    .await;
    assert_eq!(state.session.server, None);
    assert!(!secrets(&store, &issuer).0);
    stale.client.shutdown().await;
    assert_eq!(stored_issuer(dir.path()).await, None);
}
