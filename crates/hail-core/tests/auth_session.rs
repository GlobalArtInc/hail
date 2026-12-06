mod auth_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use auth_support::{
    CODE, FakeSrv, Harness, NoBrowser, PASSWORD, Script, config, credentials_step, deps, inputs,
    lock,
};
use hail_core::auth::{
    AuthClient, AuthError, ChallengeProgress, ManualClock, SecretKey, SecretKind, SecretStore,
    SecretStoreError, Session, StoreUnavailable, Transport,
};
use hail_proto::Secret;
use hail_proto::auth::OAuthErrorCode;
use tokio::task::JoinSet;

const EXPIRED: Duration = Duration::from_secs(11 * 60);

fn stored(harness: &Harness, session: &Session, kind: SecretKind) -> Option<String> {
    harness
        .store
        .load(&SecretKey::new(kind, session.issuer()))
        .unwrap()
        .map(|secret| secret.expose().to_owned())
}

async fn concurrently(session: &Session, calls: usize) -> Vec<Result<String, AuthError>> {
    let mut tasks = JoinSet::new();
    for _ in 0..calls {
        let session = session.clone();
        tasks.spawn(async move {
            session
                .access_token()
                .await
                .map(|token| token.expose().to_owned())
        });
    }
    tasks.join_all().await
}

#[tokio::test]
async fn twenty_concurrent_calls_on_an_expired_token_cause_one_refresh() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    harness.clock.advance(EXPIRED);
    let results = concurrently(&session, 20).await;
    assert_eq!(results.len(), 20);
    assert!(
        results
            .iter()
            .all(|result| result.as_deref() == Ok("access-2"))
    );
    assert_eq!(harness.server.fake.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(harness.tokens()[1]["refresh_token"], "refresh-1");
    assert_eq!(
        stored(&harness, &session, SecretKind::RefreshToken).as_deref(),
        Some("refresh-2")
    );
    assert_eq!(session.access_token().await.unwrap().expose(), "access-2");
    assert_eq!(harness.server.fake.refreshes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failed_refresh_is_shared_by_the_callers_that_waited_for_it() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    harness.server.script().refresh_failure = Some((503, "temporarily_unavailable"));
    harness.clock.advance(EXPIRED);
    let results = concurrently(&session, 20).await;
    assert!(results.iter().all(|result| matches!(
        result,
        Err(AuthError::OAuth {
            code: OAuthErrorCode::TemporarilyUnavailable,
            ..
        })
    )));
    assert_eq!(harness.server.fake.refreshes.load(Ordering::SeqCst), 1);
    harness.server.script().refresh_failure = None;
    assert_eq!(session.access_token().await.unwrap().expose(), "access-2");
}

#[tokio::test]
async fn a_rejected_refresh_ends_the_session_and_wipes_the_refresh_token() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    *lock(&harness.server.fake.refresh_token) = Some("rotated-elsewhere".to_owned());
    harness.clock.advance(EXPIRED);
    assert_eq!(
        session.access_token().await.err(),
        Some(AuthError::SessionEnded)
    );
    assert_eq!(stored(&harness, &session, SecretKind::RefreshToken), None);
    assert_eq!(
        stored(&harness, &session, SecretKind::DeviceId).as_deref(),
        Some("device-1")
    );
    assert_eq!(
        session.access_token().await.err(),
        Some(AuthError::SessionEnded)
    );
    assert_eq!(harness.server.fake.refreshes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn sign_out_revokes_the_refresh_token_and_wipes_it() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    session.sign_out().await.unwrap();
    let revokes = lock(&harness.server.fake.revokes).clone();
    assert_eq!(revokes.len(), 1);
    assert_eq!(revokes[0]["token"], "refresh-1");
    assert_eq!(revokes[0]["token_type_hint"], "refresh_token");
    assert_eq!(revokes[0]["client_id"], "hail-desktop");
    assert_eq!(stored(&harness, &session, SecretKind::RefreshToken), None);
    assert_eq!(
        session.access_token().await.err(),
        Some(AuthError::SignedOut)
    );
    session.sign_out().await.unwrap();
    assert_eq!(lock(&harness.server.fake.revokes).len(), 1);
}

#[tokio::test]
async fn a_stored_refresh_token_restores_the_session_on_first_use() {
    let harness = Harness::new(Script::default()).await;
    let first = harness.sign_in().await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let restored = harness.client.restore(&server).await.unwrap().unwrap();
    assert_eq!(restored.device_id(), first.device_id());
    assert_eq!(restored.access_token().await.unwrap().expose(), "access-2");
    assert_eq!(harness.server.fake.refreshes.load(Ordering::SeqCst), 1);
    first.sign_out().await.unwrap();
    assert!(harness.client.restore(&server).await.unwrap().is_none());
}

#[tokio::test]
async fn debug_output_never_shows_tokens_codes_or_passwords() {
    let harness = Harness::new(Script::default()).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    let step = signin.begin().await.unwrap();
    let answered = signin
        .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
        .await
        .unwrap();
    let ChallengeProgress::SignedIn(session) = &answered else {
        panic!("expected a session");
    };
    session.access_token().await.unwrap();
    let shown = format!(
        "{step:?} {signin:?} {answered:?} {session:?} {:?} {:?}",
        harness.client, harness.store
    );
    let verifier = harness.tokens()[0]["code_verifier"].clone();
    for secret in [
        "access-1",
        "refresh-1",
        PASSWORD,
        CODE,
        "session-0",
        verifier.as_str(),
    ] {
        assert!(!shown.contains(secret), "{secret} leaked into {shown}");
    }
    assert!(shown.contains("device-1"));
}

struct RefusingStore;

impl SecretStore for RefusingStore {
    fn load(&self, _: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Ok(None)
    }

    fn save(&self, _: &SecretKey, _: &Secret) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::Unavailable(StoreUnavailable::NoKeychain))
    }

    fn delete(&self, _: &SecretKey) -> Result<(), SecretStoreError> {
        Ok(())
    }
}

#[tokio::test]
async fn a_sign_in_that_cannot_store_its_refresh_token_fails() {
    let harness = Harness::new(Script {
        challenge: vec![(200, credentials_step()), (200, auth_support::code_reply())],
        ..Script::default()
    })
    .await;
    let client = AuthClient::new(
        config(Transport::TlsOrLoopbackHttp),
        deps(
            Arc::new(RefusingStore),
            Arc::new(ManualClock::new()),
            Arc::new(NoBrowser),
            Arc::new(FakeSrv::default()),
        ),
    )
    .unwrap();
    let server = client.discover(&harness.server.url()).await.unwrap();
    let mut signin = client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    let refused = signin
        .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
        .await
        .err();
    assert_eq!(
        refused,
        Some(AuthError::SecretStore(SecretStoreError::Unavailable(
            StoreUnavailable::NoKeychain
        )))
    );
    let revokes = lock(&harness.server.fake.revokes).clone();
    assert_eq!(revokes.len(), 1);
    assert_eq!(revokes[0]["token"], "refresh-1");
}
