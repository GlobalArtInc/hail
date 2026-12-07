use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_proto::discovery::Issuer;
use serde_json::Value;
use tokio::sync::oneshot;

use super::signin_tests::{finished_sign_in, serve};
use super::tests::{Harness, WAIT};
use crate::error::ErrorCode;
use crate::session;

const POLL: Duration = Duration::from_millis(10);

struct SigningOut {
    harness: Harness,
    secrets: Arc<MemorySecretStore>,
    key: SecretKey,
    answer: oneshot::Receiver<Result<Value, ErrorCode>>,
}

async fn signing_out(revoke_delay: Duration, stop_wait: Duration) -> SigningOut {
    let fake = serve().await;
    let delay = u64::try_from(revoke_delay.as_millis()).unwrap();
    fake.revoke_delay_ms.store(delay, Ordering::SeqCst);
    let mut harness = Harness::start().await;
    harness.actor.stop_wait = stop_wait;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let server = harness.actor.auth.discover(&fake.issuer).await.unwrap();
    let signed_in = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(signed_in, &server).unwrap();
    session::remember(&harness.actor.core.settings(), &issuer)
        .await
        .unwrap();

    let (reply, answer) = oneshot::channel();
    harness.actor.sign_out(reply);
    tokio::time::timeout(WAIT, async {
        while fake.revokes.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(POLL).await;
        }
    })
    .await
    .expect("the revocation did not reach the server");
    SigningOut {
        secrets: Arc::clone(&harness.secrets),
        key: SecretKey::new(SecretKind::RefreshToken, &issuer),
        harness,
        answer,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_lets_a_slow_revocation_finish_the_sign_out() {
    let mut running = signing_out(Duration::from_millis(300), WAIT).await;
    tokio::time::timeout(WAIT, running.harness.stop())
        .await
        .expect("the client did not stop");
    assert_eq!(running.answer.try_recv().unwrap(), Ok(Value::Null));
    assert!(running.secrets.load(&running.key).unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_waits_for_a_hung_revocation_no_longer_than_its_limit() {
    let limit = Duration::from_millis(500);
    let mut running = signing_out(Duration::from_secs(3600), limit).await;
    let started = Instant::now();
    tokio::time::timeout(WAIT, running.harness.stop())
        .await
        .expect("the stop waited past its limit");
    assert!(started.elapsed() >= limit);
    assert_eq!(running.answer.try_recv().unwrap(), Err(ErrorCode::Stopping));
    assert!(running.secrets.load(&running.key).unwrap().is_some());
}
