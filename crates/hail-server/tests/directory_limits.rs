mod common;
mod directory_support;
mod profile_support;
mod tokens_support;

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use directory_support::{DIRECTORY, page, person, refused, search, search_on};
use hail_server::api::{DirectoryApi, DirectorySettings, directory_router};
use hail_server::store::users::{self, UserChanges};
use serde_json::json;
use tokens_support::{Harness, send};
use uuid::Uuid;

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
async fn namesakes_are_paged_by_id_without_gaps_or_repeats() {
    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Ada"), json!({})).await;
    let mut created = Vec::new();
    for index in 0..40 {
        let email = format!("same{index}@own.test");
        created.push((person(&h, &email, Some("Pending"), json!({})).await, email));
    }
    created.sort();
    for (id, email) in created.iter().rev() {
        let changes = UserChanges {
            email: email.clone(),
            display_name: Some("Same Name".to_owned()),
            attributes: json!({}),
            must_change_password: false,
        };
        users::update(&h.pool, &h.scope, *id, &changes)
            .await
            .unwrap();
    }
    let namesakes: Vec<Uuid> = created.iter().map(|(id, _)| *id).collect();
    let access = h.sign_in(ada, None).await.access;
    for (filter, limit) in [("", 7), ("q=same&", 3)] {
        let mut seen = Vec::new();
        let mut cursor = String::new();
        loop {
            let query = format!("{filter}limit={limit}&cursor={cursor}");
            let current = page(&search(&h, &access, &query).await);
            assert!(current.entries.len() <= limit);
            seen.extend(
                current
                    .entries
                    .iter()
                    .filter(|entry| entry.name == "Same Name")
                    .map(|entry| Uuid::parse_str(&entry.id).unwrap()),
            );
            match current.next_cursor {
                Some(next) => cursor = next,
                None => break,
            }
        }
        assert_eq!(seen, namesakes, "{filter}limit={limit}");
    }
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

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_server_allows_each_user_120_searches_a_minute() {
    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Ada"), json!({})).await;
    let bob = person(&h, "bob@own.test", Some("Bob"), json!({})).await;
    let ada_access = h.sign_in(ada, None).await.access;
    let bob_access = h.sign_in(bob, None).await.access;
    for _ in 0..120 {
        page(&search(&h, &ada_access, "limit=1").await);
    }
    let reply = search(&h, &ada_access, "limit=1").await;
    refused(&reply, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert!(reply.headers.contains_key(header::RETRY_AFTER));
    page(&search(&h, &bob_access, "limit=1").await);
    h.finish().await;
}
