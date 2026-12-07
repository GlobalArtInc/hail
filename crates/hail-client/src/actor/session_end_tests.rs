use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore, SecretStoreError};
use hail_core::history::{HistoryAccount, HistoryKind, HistoryQuery, NewEntry};
use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use serde_json::Value;
use tokio::sync::oneshot;

use super::SessionState;
use super::signin_tests::{finished_sign_in, serve};
use super::tests::{Harness, WAIT};
use crate::error::ErrorCode;
use crate::session::{self, Stored};

struct Flaky {
    inner: Arc<MemorySecretStore>,
    refusing: AtomicBool,
}

impl SecretStore for Flaky {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        self.inner.load(key)
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        self.inner.save(key, value)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        if self.refusing.load(Ordering::SeqCst) {
            return Err(SecretStoreError::Locked);
        }
        self.inner.delete(key)
    }
}

async fn flaky_harness() -> (Harness, Arc<Flaky>) {
    let memory = Arc::new(MemorySecretStore::new());
    let flaky = Arc::new(Flaky {
        inner: Arc::clone(&memory),
        refusing: AtomicBool::new(false),
    });
    let harness = Harness::start_with(memory, flaky.clone()).await;
    (harness, flaky)
}

async fn sign_out(harness: &mut Harness) -> Result<Value, ErrorCode> {
    let (reply, answer) = oneshot::channel();
    harness.actor.sign_out(reply);
    harness.drive(answer).await
}

pub(super) async fn record(harness: &Harness, call_id: u64, account: HistoryAccount) {
    let entry = NewEntry {
        call_id,
        account,
        kind: HistoryKind::Answered,
        peer: "sip:100@pbx.example".to_owned(),
        display_name: None,
        started: SystemTime::now() - Duration::from_secs(60),
        duration: Duration::from_secs(12),
        connected: true,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    };
    assert!(harness.actor.core.history().record(entry).await.unwrap());
}

pub(super) async fn calls(harness: &Harness) -> Vec<u64> {
    let page = harness
        .actor
        .core
        .history()
        .page(HistoryQuery::first(50))
        .await
        .unwrap();
    page.entries.iter().map(|entry| entry.call_id).collect()
}

async fn stored_issuer(harness: &Harness) -> Option<Issuer> {
    match session::stored(&harness.actor.core.settings()).await {
        Stored::Issuer(issuer) => Some(issuer),
        Stored::None | Stored::Unreadable => None,
    }
}

async fn kept_unrestored(harness: &Harness, issuer: &Issuer, key: &SecretKey) {
    assert!(matches!(harness.actor.session, SessionState::Unrestored));
    assert!(!harness.actor.session_wire().reachable);
    assert_eq!(stored_issuer(harness).await.as_ref(), Some(issuer));
    assert!(harness.secrets.load(key).unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_out_that_cannot_delete_the_token_stays_signed_in_until_one_wipes_the_session() {
    let fake = serve().await;
    let (mut harness, flaky) = flaky_harness().await;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);
    let server = harness.actor.auth.discover(&fake.issuer).await.unwrap();
    let signed_in = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(signed_in, &server).unwrap();
    session::remember(&harness.actor.core.settings(), &issuer)
        .await
        .unwrap();

    flaky.refusing.store(true, Ordering::SeqCst);
    assert_eq!(sign_out(&mut harness).await, Err(ErrorCode::Failed));
    kept_unrestored(&harness, &issuer, &key).await;
    assert_eq!(sign_out(&mut harness).await, Err(ErrorCode::Failed));
    kept_unrestored(&harness, &issuer, &key).await;

    record(
        &harness,
        1,
        HistoryAccount::provisioned(issuer.as_str(), "first"),
    )
    .await;
    record(&harness, 2, HistoryAccount::manual("home")).await;
    flaky.refusing.store(false, Ordering::SeqCst);
    assert_eq!(sign_out(&mut harness).await, Ok(Value::Null));
    assert!(matches!(harness.actor.session, SessionState::PersonalOnly));
    assert_eq!(stored_issuer(&harness).await, None);
    assert!(harness.secrets.load(&key).unwrap().is_none());
    assert_eq!(calls(&harness).await, [2]);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_session_without_its_token_is_wiped_and_forgotten_at_restore() {
    let mut harness = Harness::start().await;
    let issuer: Issuer = "https://hail.example".parse().unwrap();
    session::remember(&harness.actor.core.settings(), &issuer)
        .await
        .unwrap();
    record(
        &harness,
        1,
        HistoryAccount::provisioned(issuer.as_str(), "first"),
    )
    .await;

    let (reply, answer) = oneshot::channel();
    harness.actor.retry_restore(reply);
    assert_eq!(harness.drive(answer).await, Ok(Value::Null));
    assert!(matches!(harness.actor.session, SessionState::None));
    assert_eq!(stored_issuer(&harness).await, None);
    assert!(calls(&harness).await.is_empty());
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_cannot_be_stored_fails_the_sign_in_and_is_signed_out() {
    let fake = serve().await;
    let mut harness = Harness::start().await;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);
    let server = harness.actor.auth.discover(&fake.issuer).await.unwrap();
    let signed_in = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(signed_in, &server).unwrap();

    let (reply, answer) = oneshot::channel();
    harness
        .actor
        .keep_session(reply, issuer, std::future::ready(Err(())));
    assert_eq!(harness.drive(answer).await, Err(ErrorCode::Failed));
    tokio::time::timeout(WAIT, async {
        while !matches!(harness.actor.session, SessionState::PersonalOnly) {
            let joined = harness.actor.work.join_next_with_id().await.unwrap();
            harness.actor.finished(joined);
        }
    })
    .await
    .expect("the unstored session was not signed out");
    assert!(harness.secrets.load(&key).unwrap().is_none());
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 1);
    harness.stop().await;
}
