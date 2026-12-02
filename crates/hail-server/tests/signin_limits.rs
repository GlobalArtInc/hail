mod common;
mod signin_support;
mod tokens_support;

use std::net::SocketAddr;

use axum::http::StatusCode;
use hail_server::http::PeerAddr;
use hail_server::signin::{LockoutPolicy, SigninSettings};
use signin_support::{
    Options, PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of, fail, next_form,
    without_session,
};
use time::Duration;
use tokens_support::{DESKTOP_CLIENT, form_request, send};

const HOME: &str = "198.51.100.7:4000";
const NEIGHBOUR: &str = "198.51.100.99:4000";
const ELSEWHERE: &str = "203.0.113.5:4000";

fn reasons(events: &[serde_json::Value]) -> Vec<String> {
    events
        .iter()
        .map(|details| details["reason"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_lock_holds_one_network_only_and_attempts_during_it_change_nothing() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10, HOME).await;
    assert_eq!(harness.audit("sign_in_locked").await.len(), 1);
    let home = harness.network_key("ada@example.com", Some(HOME)).await;
    let locked = harness.failures(&home).await.unwrap();
    assert_eq!(locked.count, 10);
    assert_eq!(
        locked.locked_until.unwrap() - harness.tokens.now(),
        Duration::minutes(1)
    );

    let jobs = harness.signin.hasher().jobs();
    harness.clock.advance(Duration::seconds(30));
    for peer in [HOME, NEIGHBOUR] {
        let refused = harness
            .attempt_from("ada@example.com", PASSWORD, peer)
            .await;
        assert_step(&refused, "credentials", Some("invalid_credentials"));
    }
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    assert_eq!(harness.failures(&home).await.unwrap(), locked);
    assert_eq!(harness.audit("sign_in_locked").await.len(), 1);

    let other = harness
        .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
        .await;
    code_of(&other);

    harness.clock.advance(Duration::seconds(31));
    fail(&harness, "ada@example.com", 1, HOME).await;
    let escalated = harness.failures(&home).await.unwrap();
    assert_eq!(escalated.count, 11);
    assert_eq!(
        escalated.locked_until.unwrap() - harness.tokens.now(),
        Duration::minutes(2)
    );
    harness.clock.advance(Duration::seconds(121));
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    assert!(harness.failures(&home).await.is_none());
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn counters_reset_only_after_a_quiet_window_or_a_success() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let home = harness.network_key("ada@example.com", Some(HOME)).await;
    fail(&harness, "ada@example.com", 9, HOME).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    assert!(harness.failures(&home).await.is_none());

    fail(&harness, "ada@example.com", 10, HOME).await;
    harness.clock.advance(Duration::minutes(10));
    fail(&harness, "ada@example.com", 1, HOME).await;
    assert_eq!(harness.failures(&home).await.unwrap().count, 11);
    harness.clock.advance(Duration::minutes(14));
    fail(&harness, "ada@example.com", 1, HOME).await;
    assert_eq!(harness.failures(&home).await.unwrap().count, 12);
    harness.clock.advance(Duration::minutes(15));
    fail(&harness, "ada@example.com", 1, HOME).await;
    assert_eq!(harness.failures(&home).await.unwrap().count, 13);
    harness.clock.advance(Duration::minutes(31));
    fail(&harness, "ada@example.com", 1, HOME).await;
    let reset = harness.failures(&home).await.unwrap();
    assert_eq!(reset.count, 1);
    assert!(reset.locked_until.is_none());
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn failures_spread_over_networks_lock_the_name_for_everyone() {
    let harness = SigninHarness::with(Options {
        settings: SigninSettings {
            policy: Default::default(),
            lockout: LockoutPolicy {
                name_threshold: 12,
                ..LockoutPolicy::default()
            },
        },
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    for network in 1..=4 {
        fail(
            &harness,
            "ada@example.com",
            3,
            &format!("192.0.{network}.1:4000"),
        )
        .await;
    }
    let locks = harness.audit("sign_in_locked").await;
    assert_eq!(locks.len(), 1);
    assert_eq!(locks[0]["scopes"], serde_json::json!(["name"]));
    let refused = harness
        .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
        .await;
    assert_step(&refused, "credentials", Some("invalid_credentials"));
    harness
        .clock
        .advance(Duration::minutes(15) + Duration::seconds(1));
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
            .await,
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unknown_names_lock_alike_and_leave_no_audit_trail() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10, HOME).await;
    fail(&harness, "ghost@example.com", 10, HOME).await;
    let ghost = harness.network_key("ghost@example.com", Some(HOME)).await;
    assert!(
        harness
            .failures(&ghost)
            .await
            .unwrap()
            .locked_until
            .is_some()
    );
    let jobs = harness.signin.hasher().jobs();
    let existing = harness
        .attempt_from("ada@example.com", PASSWORD, HOME)
        .await;
    let unknown = harness
        .attempt_from("ghost@example.com", PASSWORD, HOME)
        .await;
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    assert_eq!(existing.status, unknown.status);
    assert_eq!(
        without_session(&existing.body),
        without_session(&unknown.body)
    );
    assert_eq!(harness.audit("sign_in_locked").await.len(), 1);
    assert_eq!(
        reasons(&harness.audit("sign_in_failed").await),
        vec!["wrong_password"; 10]
    );
    let audit = harness.audit_text().await;
    assert!(!audit.contains("ghost") && !audit.contains("anonymous"));
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn failure_audit_is_capped_per_user_while_the_metric_counts_all() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    for network in 1..=3 {
        fail(
            &harness,
            "ada@example.com",
            9,
            &format!("192.0.{network}.1:4000"),
        )
        .await;
    }
    assert_eq!(harness.audit("sign_in_failed").await.len(), 20);
    let metrics = send(
        &harness.router,
        axum::http::Request::get("/metrics")
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert!(
        metrics
            .raw()
            .contains(r#"hail_token_rejections_total{endpoint="challenge",reason="input"} 27"#),
        "{}",
        metrics.raw()
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn lock_audit_has_its_own_cap_per_user() {
    let harness = SigninHarness::with(Options {
        settings: SigninSettings {
            policy: Default::default(),
            lockout: LockoutPolicy {
                threshold: 1,
                name_threshold: 1000,
                ..LockoutPolicy::default()
            },
        },
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    for network in 1..=21 {
        fail(
            &harness,
            "ada@example.com",
            1,
            &format!("192.0.{network}.1:4000"),
        )
        .await;
    }
    assert_eq!(harness.audit("sign_in_locked").await.len(), 20);
    assert_eq!(harness.audit("sign_in_failed").await.len(), 20);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_address_gets_twenty_failures_a_minute_even_in_parallel() {
    let harness = SigninHarness::with(Options {
        challenge_failures: 20,
        connections: 16,
        ..Options::default()
    })
    .await;
    let mut forms = Vec::new();
    for index in 0..100 {
        let started = harness.start_from(HOME).await;
        forms.push(next_form(
            "hail-desktop",
            &started.session,
            &[("username", &format!("u{index}@example.com"))],
        ));
    }
    let mut tasks = tokio::task::JoinSet::new();
    for form in forms {
        let router = harness.router.clone();
        tasks.spawn(async move {
            let mut request = form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT));
            request
                .extensions_mut()
                .insert(PeerAddr(HOME.parse::<SocketAddr>().unwrap()));
            send(&router, request).await
        });
    }
    let mut processed = 0;
    let mut limited = 0;
    while let Some(reply) = tasks.join_next().await {
        let reply = reply.unwrap();
        match reply.status {
            StatusCode::OK => processed += 1,
            StatusCode::TOO_MANY_REQUESTS => limited += 1,
            other => panic!("unexpected {other}: {}", reply.summary()),
        }
    }
    assert_eq!((processed, limited), (20, 80));
    let elsewhere = harness.start_from(ELSEWHERE).await;
    assert_eq!(elsewhere.reply.status, StatusCode::OK);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn forwarded_for_is_ignored_without_trusted_proxies() {
    let harness = SigninHarness::with(Options {
        challenge_failures: 20,
        ..Options::default()
    })
    .await;
    let mut sessions = Vec::new();
    for _ in 0..21 {
        sessions.push(harness.start_from(HOME).await.session);
    }
    for (index, session) in sessions.iter().enumerate() {
        let form = next_form("hail-desktop", session, &[("username", "u@example.com")]);
        let mut request = form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT));
        request
            .extensions_mut()
            .insert(PeerAddr(HOME.parse::<SocketAddr>().unwrap()));
        request.headers_mut().insert(
            "x-forwarded-for",
            format!("203.0.{index}.9").parse().unwrap(),
        );
        let reply = send(&harness.router, request).await;
        if index < 20 {
            assert_step(&reply, "credentials", Some("invalid_credentials"));
        } else {
            assert_oauth_error(&reply, 429, "temporarily_unavailable");
        }
    }
    harness.finish().await;
}
