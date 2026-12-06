mod common;
mod directory_support;
mod profile_support;
mod tokens_support;

use std::collections::BTreeSet;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use directory_support::{DIRECTORY, page, person, refused, search, search_on};
use hail_server::api::{DirectoryApi, DirectorySettings, directory_router};
use serde_json::json;
use tokens_support::{Harness, send};

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn bad_queries_are_refused_as_problems() {
    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Ada"), json!({})).await;
    let access = h.sign_in(ada, None).await.access;
    let longest = "ж".repeat(64);
    assert_eq!(
        page(&search(&h, &access, &format!("q={longest}")).await)
            .entries
            .len(),
        0
    );
    page(&search(&h, &access, "limit=50").await);
    page(&search(&h, &access, "limit=1").await);
    for query in [
        format!("q={longest}a"),
        "q=a%00b".to_owned(),
        "q=a&q=b".to_owned(),
        "limit=0".to_owned(),
        "limit=51".to_owned(),
        "limit=1000".to_owned(),
        "limit=ten".to_owned(),
    ] {
        refused(
            &search(&h, &access, &query).await,
            StatusCode::BAD_REQUEST,
            "invalid_request",
        );
    }
    for cursor in ["x", "AQ", "AgAAAAAAAAAAAAAAAAAAAAA"] {
        let reply = search(&h, &access, &format!("cursor={cursor}")).await;
        refused(&reply, StatusCode::BAD_REQUEST, "invalid_cursor");
    }
    let anonymous = Request::get(DIRECTORY).body(Body::empty()).unwrap();
    let reply = send(&h.router, anonymous).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn pages_follow_rank_then_name_and_stay_stable_under_inserts() {
    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Ada Admin"), json!({})).await;
    for index in [7, 2, 5, 1, 6, 3, 4] {
        let email = format!("member{index}@own.test");
        person(&h, &email, Some(&format!("Team Member {index}")), json!({})).await;
    }
    person(&h, "memmber@own.test", Some("Team Memmber"), json!({})).await;
    let access = h.sign_in(ada, None).await.access;
    let mut seen = Vec::new();
    let mut cursor = String::new();
    for round in 0.. {
        let query = format!("q=member&limit=3&cursor={cursor}");
        let current = page(&search(&h, &access, &query).await);
        seen.extend(current.entries.iter().map(|entry| entry.name.clone()));
        if round == 0 {
            person(&h, "early@own.test", Some("Team Member 0"), json!({})).await;
        }
        match current.next_cursor {
            Some(next) => cursor = next,
            None => break,
        }
    }
    let members: Vec<String> = (1..=7)
        .map(|index| format!("Team Member {index}"))
        .collect();
    assert_eq!(seen[..7], members[..]);
    assert_eq!(seen.len(), 8);
    assert_eq!(seen[7], "Team Memmber");
    let mut everyone = BTreeSet::new();
    let mut cursor = String::new();
    loop {
        let current = page(&search(&h, &access, &format!("limit=2&cursor={cursor}")).await);
        assert!(current.entries.len() <= 2);
        for entry in current.entries {
            assert!(everyone.insert(entry.id), "an entry came twice");
        }
        match current.next_cursor {
            Some(next) => cursor = next,
            None => break,
        }
    }
    assert_eq!(everyone.len(), 10);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn searches_are_limited_per_user_and_a_full_table_refuses_newcomers() {
    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Ada"), json!({})).await;
    let bob = person(&h, "bob@own.test", Some("Bob"), json!({})).await;
    let settings = DirectorySettings {
        per_user_per_minute: 2,
        tracked_users: 1,
        ..DirectorySettings::default()
    };
    let router = directory_router(h.tokens.clone(), DirectoryApi::new(&settings));
    let ada_access = h.sign_in(ada, None).await.access;
    let other_device = h.sign_in(ada, None).await.access;
    let bob_access = h.sign_in(bob, None).await.access;
    page(&search_on(&router, &ada_access, "q=ada").await);
    page(&search_on(&router, &other_device, "q=a").await);
    for access in [&ada_access, &other_device, &bob_access] {
        let reply = search_on(&router, access, "q=ada").await;
        refused(&reply, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
        let retry: u64 = reply.headers[header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=60).contains(&retry), "{retry}");
    }
    page(&search(&h, &bob_access, "q=ada").await);
    h.finish().await;
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_search_text_reaches_neither_logs_nor_metrics() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Quixotically Zanzibar"), json!({})).await;
    let access = h.sign_in(ada, None).await.access;
    let marker = "zanzibar";
    for query in [
        format!("q={marker}"),
        format!("q={marker}x&limit=1"),
        "q=za".to_owned(),
        format!("q={marker}%00"),
        format!("q={}", marker.repeat(9)),
        format!("q={marker}&cursor=garbage"),
    ] {
        search(&h, &access, &query).await;
    }
    let metrics = send(
        &h.router,
        Request::get("/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(metrics.status, StatusCode::OK);
    assert!(metrics.raw().contains("/api/v1/directory"));
    assert!(!metrics.raw().to_lowercase().contains(marker));
    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("app_user"), "no statements were logged");
    assert!(
        !logs.to_lowercase().contains(marker),
        "the search text reached the logs"
    );
    h.finish().await;
}
