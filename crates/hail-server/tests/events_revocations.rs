mod common;
mod events_support;
mod tokens_support;

use axum::http::StatusCode;
use hail_proto::events::{CLOSE_SESSION_REVOKED, EventType};
use hail_server::events::EventSettings;
use hail_server::store::events::{self, RevokedSession};
use hail_server::store::{sessions, users};

use events_support::{Client, Replica, close_code, next_event, quick, session_of};
use tokens_support::Harness;

async fn told_and_closed(client: &mut Client) {
    assert_eq!(next_event(client).await.r#type, EventType::SessionRevoked);
    assert_eq!(close_code(client).await, Some(CLOSE_SESSION_REVOKED));
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disabling_a_user_tells_and_closes_its_streams() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    users::disable(&h.pool, &h.scope, ada).await.unwrap();
    told_and_closed(&mut client).await;
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn signing_a_user_out_everywhere_tells_and_closes_its_streams() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    let revoked = sessions::revoke_for_user(&h.pool, &h.scope, ada)
        .await
        .unwrap();
    assert_eq!(revoked, 1);
    told_and_closed(&mut client).await;
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn reusing_a_refresh_token_tells_and_closes_the_stream() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    assert_eq!(h.refresh(&signed.refresh).await.status, StatusCode::OK);
    assert_eq!(
        h.refresh(&signed.refresh).await.status,
        StatusCode::BAD_REQUEST
    );
    told_and_closed(&mut client).await;
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_new_session_on_the_same_device_tells_and_closes_the_old_stream() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    h.sign_in(ada, signed.device_id.as_deref()).await;
    told_and_closed(&mut client).await;
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_revocation_found_by_the_periodic_check_is_told_before_closing() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, quick()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    let session = session_of(&h.pool, signed.device_id.as_deref().unwrap()).await;
    let mut tx = h.pool.begin().await.unwrap();
    sqlx::query("set local session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("update session set revoked_at = now() where id = $1")
        .bind(session)
        .execute(&mut *tx)
        .await
        .unwrap();
    let revoked = RevokedSession {
        id: session,
        user_id: ada,
    };
    events::sessions_revoked(&mut tx, &h.scope, &[revoked])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    told_and_closed(&mut client).await;
    r.stop().await;
    h.finish().await;
}
