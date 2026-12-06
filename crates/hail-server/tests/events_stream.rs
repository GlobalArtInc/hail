mod common;
mod events_support;
mod tokens_support;

use std::sync::Arc;
use std::time::Duration;

use hail_proto::events::{CLOSE_ACCESS_TOKEN_EXPIRED, CLOSE_SESSION_REVOKED, EventType};
use hail_server::events::EventSettings;
use hail_server::store::{devices, sessions};
use hail_server::tokens::{Clock, ManualClock};
use serde_json::json;
use uuid::Uuid;

use events_support::{
    Frame, Replica, WAIT, close_code, connect, kinds, next_event, next_frame, publish,
    publish_data, quick, session_of, silent, silent_for, wait_for_open,
};
use tokens_support::Harness;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_slow_client_is_dropped_instead_of_buffered() {
    let h = Harness::new(4).await;
    let settings = EventSettings {
        send_timeout: Duration::from_millis(200),
        ..EventSettings::default()
    };
    let r = Replica::start(&h, settings).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = connect(r.address, &signed.access, "", &[], Some(4096))
        .await
        .unwrap();
    wait_for_open(&r.events, 1).await;
    let published = 2000;
    let data = json!({ "padding": "x".repeat(3900) });
    publish_data(&r.pool, &h.scope, ada, &data, published).await;
    wait_for_open(&r.events, 0).await;

    let mut received = 0;
    loop {
        match next_frame(&mut client, WAIT).await {
            Some(Frame::Event(_)) => received += 1,
            Some(Frame::Ping) => {}
            _ => break,
        }
    }
    assert!(received < published, "{received} of {published} delivered");
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_revoked_device_is_told_and_closed_and_a_silent_revocation_is_noticed() {
    let h = Harness::new(4).await;
    let pushed = Replica::start(&h, EventSettings::default()).await;
    let rechecking = Replica::start(&h, quick()).await;
    let ada = h.user("ada@example.test").await;
    let first = h.sign_in(ada, None).await;
    let second = h.sign_in(ada, None).await;
    let mut one = pushed.connect(&first.access, "").await;
    let mut two = rechecking.connect(&second.access, "").await;

    let device = Uuid::parse_str(first.device_id.as_deref().unwrap()).unwrap();
    devices::revoke(&h.pool, &h.scope, device).await.unwrap();
    let told = [next_event(&mut one).await, next_event(&mut one).await];
    assert_eq!(kinds(&told), ["device_revoked", "session_revoked"]);
    assert_eq!(close_code(&mut one).await, Some(CLOSE_SESSION_REVOKED));
    assert!(silent(&mut two).await);

    let session = session_of(&h.pool, second.device_id.as_deref().unwrap()).await;
    sqlx::query("update session set revoked_at = now() where id = $1")
        .bind(session)
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(close_code(&mut two).await, Some(CLOSE_SESSION_REVOKED));

    pushed.stop().await;
    rechecking.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn resume_replays_only_the_readers_own_events_and_resyncs_otherwise() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let bob = h.user("bob@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let other = h.sign_in(ada, None).await;
    publish(&r.pool, &h.scope, EventType::DirectoryChanged, &[bob]).await;
    publish(&r.pool, &h.scope, EventType::ProfileChanged, &[ada]).await;
    let other_session = session_of(&h.pool, other.device_id.as_deref().unwrap()).await;
    sessions::revoke(&h.pool, &h.scope, other_session)
        .await
        .unwrap();
    publish(&r.pool, &h.scope, EventType::DirectoryChanged, &[ada]).await;

    let mut client = r.connect(&signed.access, "?last_event_id=0").await;
    let replay = [next_event(&mut client).await, next_event(&mut client).await];
    assert_eq!(kinds(&replay), ["profile_changed", "directory_changed"]);
    assert_eq!([&replay[0].id, &replay[1].id], ["1", "3"]);
    assert!(silent(&mut client).await);
    drop(client);
    wait_for_open(&r.events, 0).await;

    sqlx::query(
        "update event set created_at = created_at - interval '2 days' where user_id = $1 and id = 1",
    )
    .bind(ada)
    .execute(&h.pool)
    .await
    .unwrap();
    assert_eq!(r.events.clean_up().await.unwrap(), 1);
    for (query, reason) in [
        ("?last_event_id=0", "expired_last_event_id"),
        ("?last_event_id=4", "unknown_last_event_id"),
        ("?last_event_id=x", "unknown_last_event_id"),
    ] {
        let mut client = r.connect(&signed.access, query).await;
        let resync = next_event(&mut client).await;
        assert_eq!(resync.r#type, EventType::Resync, "{query}");
        assert_eq!(resync.id, "3", "{query}");
        assert_eq!(resync.data.unwrap()["reason"], reason, "{query}");
        assert!(silent(&mut client).await, "{query}");
        drop(client);
        wait_for_open(&r.events, 0).await;
    }
    let mut kept = r.connect(&signed.access, "?last_event_id=1").await;
    assert_eq!(next_event(&mut kept).await.id, "3");

    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_expiring_access_token_ends_the_stream_with_4001() {
    let h = Harness::new(4).await;
    let later = h.clock.now() + time::Duration::seconds(600 + 30 - 1);
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(later));
    let r = Replica::start_with(&h, EventSettings::default(), clock).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    assert_eq!(
        close_code(&mut client).await,
        Some(CLOSE_ACCESS_TOKEN_EXPIRED)
    );
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_client_that_stops_answering_pings_is_closed() {
    let h = Harness::new(4).await;
    let settings = EventSettings {
        ping_interval: Duration::from_millis(500),
        idle_timeout: Duration::from_secs(5),
        ..EventSettings::default()
    };
    let r = Replica::start(&h, settings).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut answering = r.connect(&signed.access, "").await;
    let deaf = r.connect(&signed.access, "").await;
    assert!(silent_for(&mut answering, Duration::from_secs(8)).await);
    wait_for_open(&r.events, 1).await;
    assert!(silent(&mut answering).await);
    drop(deaf);
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_idle_stream_is_closed_at_the_idle_timeout_without_waiting_for_a_ping() {
    let h = Harness::new(4).await;
    let settings = EventSettings {
        ping_interval: Duration::from_secs(60),
        idle_timeout: Duration::from_secs(1),
        ..EventSettings::default()
    };
    let r = Replica::start(&h, settings).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    assert_eq!(close_code(&mut client).await, Some(1001));
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn retention_is_measured_by_the_database_clock() {
    let h = Harness::new(4).await;
    let ahead = h.clock.now() + time::Duration::hours(25);
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(ahead));
    let r = Replica::start_with(&h, EventSettings::default(), clock).await;
    let ada = h.user("ada@example.test").await;
    publish(&r.pool, &h.scope, EventType::ProfileChanged, &[ada]).await;
    publish(&r.pool, &h.scope, EventType::DirectoryChanged, &[ada]).await;
    assert_eq!(r.events.clean_up().await.unwrap(), 0);
    sqlx::query("update event set created_at = now() - interval '24 hours 1 minute' where id = 1")
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(r.events.clean_up().await.unwrap(), 1);
    r.stop().await;
    h.finish().await;
}
