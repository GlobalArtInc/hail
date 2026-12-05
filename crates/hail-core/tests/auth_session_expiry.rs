mod auth_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use auth_support::{Harness, PASSWORD, Script, inputs};
use hail_core::auth::{AuthError, SecretKey, SecretKind, SecretStore, Session};
use hail_proto::Secret;
use tokio::task::JoinSet;

const EXPIRED: Duration = Duration::from_secs(11 * 60);

async fn token(session: &Session) -> String {
    session.access_token().await.unwrap().expose().to_owned()
}

fn refreshes(harness: &Harness) -> usize {
    harness.server.fake.refreshes.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_token_is_refreshed_after_a_sleep_only_the_wall_clock_saw() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    harness.clock.sleep(Duration::from_secs(3600));
    assert_eq!(token(&session).await, "access-2");
    assert_eq!(refreshes(&harness), 1);
}

#[tokio::test]
async fn a_wall_clock_set_back_does_not_extend_the_token() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    harness.clock.set_wall_back(Duration::from_secs(3600));
    harness.clock.advance(EXPIRED);
    assert_eq!(token(&session).await, "access-2");
}

#[tokio::test]
async fn the_token_is_refreshed_thirty_seconds_before_it_expires() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    harness.clock.advance(Duration::from_secs(569));
    assert_eq!(token(&session).await, "access-1");
    harness.clock.advance(Duration::from_secs(2));
    assert_eq!(token(&session).await, "access-2");
}

#[tokio::test]
async fn consecutive_refreshes_send_the_latest_rotated_token() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    harness.clock.advance(EXPIRED);
    assert_eq!(token(&session).await, "access-2");
    harness.clock.advance(EXPIRED);
    assert_eq!(token(&session).await, "access-3");
    assert_eq!(harness.tokens()[2]["refresh_token"], "refresh-2");
    let stored = harness
        .store
        .load(&SecretKey::new(SecretKind::RefreshToken, session.issuer()))
        .unwrap();
    assert_eq!(stored.as_ref().map(Secret::expose), Some("refresh-3"));
}

#[tokio::test]
async fn tokens_that_are_not_bearer_or_have_no_lifetime_are_refused() {
    for (token_type, expires_in) in [("DPoP", 600), ("Bearer", 0)] {
        let harness = Harness::new(Script {
            token_type,
            expires_in,
            ..Script::default()
        })
        .await;
        let server = harness
            .client
            .discover(&harness.server.url())
            .await
            .unwrap();
        let mut signin = harness.client.challenge(&server, "local").unwrap();
        signin.begin().await.unwrap();
        let refused = signin
            .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
            .await;
        assert!(
            matches!(refused, Err(AuthError::UnsupportedToken)),
            "{token_type} {expires_in}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_for_all_callers() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    let rejected = session.access_token().await.unwrap();
    let mut tasks = JoinSet::new();
    for _ in 0..20 {
        let session = session.clone();
        let rejected = rejected.clone();
        tasks.spawn(async move {
            session
                .refresh_after_rejection(&rejected)
                .await
                .map(|token| token.expose().to_owned())
        });
    }
    let results = tasks.join_all().await;
    assert!(
        results
            .iter()
            .all(|result| result.as_deref() == Ok("access-2"))
    );
    assert_eq!(refreshes(&harness), 1);
    assert_eq!(token(&session).await, "access-2");
    let stale = session
        .refresh_after_rejection(&rejected)
        .await
        .map(|token| token.expose().to_owned());
    assert_eq!(stale.as_deref(), Ok("access-2"));
    assert_eq!(refreshes(&harness), 1);
}

#[tokio::test]
async fn a_rejected_token_is_not_handed_out_again_after_a_failed_refresh() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;
    let rejected = session.access_token().await.unwrap();
    harness.server.script().refresh_failure = Some((503, "temporarily_unavailable"));
    assert!(session.refresh_after_rejection(&rejected).await.is_err());
    harness.server.script().refresh_failure = None;
    assert_eq!(token(&session).await, "access-2");
}
