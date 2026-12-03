mod common;
mod credentials_support;
mod profile_support;
mod tokens_support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use credentials_support::*;
use hail_proto::profile::CredentialMode;
use hail_server::api::{CredentialsApi, STORE_TIMEOUT};
use hail_server::config::{Config, CredentialsConfig};
use hail_server::http;
use hail_server::oauth::OAuthState;
use hail_server::secrets::{PURPOSE_SIGNING_KEY, PURPOSE_SIP_ACCOUNT};
use hail_server::serve;
use hail_server::store::{devices, groups, sessions, users};
use hail_server::tokens::ManualClock;
use profile_support::{
    account, account_with, assign_group, assign_user, group, server, set_server_settings,
};
use serde_json::{Value, json};
use tokens_support::{
    DESKTOP_CLIENT, HangingStore, Harness, app_state, assert_invalid_token, code_form, issued,
    lazy_pool, limits, secret_store, send, service_with,
};
use uuid::Uuid;

#[tokio::test]
async fn other_methods_get_405_and_anonymous_requests_get_401_never_cached() {
    let pool = lazy_pool();
    let clock = Arc::new(ManualClock::starting_now());
    let tokens = service_with(&pool, clock, secret_store(&pool));
    let api = http::app_router_with(
        app_state(pool),
        OAuthState::new(tokens, limits(1, 1)),
        CredentialsApi::new(&CredentialsConfig::default()),
        true,
    );
    let id = Uuid::now_v7().to_string();
    for method in ["GET", "PUT", "DELETE", "PATCH", "HEAD"] {
        let reply = send(&api, request(method, "x", &id, None, None)).await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
        assert_eq!(reply.headers[header::ALLOW], "POST", "{method}");
        assert_never_cached(&reply);
    }
    let anonymous = send(&api, Request::post(uri(&id)).body(Body::empty()).unwrap()).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous.body["code"], "unauthorized");
    assert_never_cached(&anonymous);
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn direct_and_group_assignments_deliver_the_stored_password_and_audit_it() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let team = group(&h, "team", &[ada]).await;
    let direct = line(&h, "sip:1001@pbx.example", Some(PASSWORD)).await;
    let shared = line(&h, "sip:1002@pbx.example", Some(SHARED_PASSWORD)).await;
    sqlx::query("update sip_account set auth_user = null where id = $1")
        .bind(shared)
        .execute(&h.pool)
        .await
        .unwrap();
    assign_user(&h, direct, ada, 1).await;
    assign_group(&h, shared, team, 2).await;
    let signed_in = h.sign_in(ada, None).await;
    let access = &signed_in.access;

    let first = delivered(&fetch(&api, access, direct).await);
    assert!(
        first.password.expose() == PASSWORD,
        "the delivered password differs from the stored one"
    );
    assert_eq!(first.account_id, direct.to_string());
    assert_eq!(first.mode, CredentialMode::Static);
    assert_eq!(first.auth_user, "auth-sip:1001@pbx.example");
    assert!(first.realm.is_none() && first.expires_at.is_none());

    let with_body = request(
        "POST",
        access,
        &shared.to_string(),
        Some(DESKTOP_CLIENT),
        Some(("application/json", " {} ")),
    );
    let reply = send(&api, with_body).await;
    let second = delivered(&reply);
    assert!(
        second.password.expose() == SHARED_PASSWORD,
        "the delivered password differs from the stored one"
    );
    assert_eq!(second.auth_user, "1002");
    assert!(reply.body.get("realm").is_none() && reply.body.get("expires_at").is_none());

    for (media, text, status, code) in [
        (
            "application/json",
            r#"{"x":1}"#,
            StatusCode::BAD_REQUEST,
            "invalid_body",
        ),
        (
            "text/plain",
            "{}",
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
        ),
    ] {
        let id = direct.to_string();
        let bad = request(
            "POST",
            access,
            &id,
            Some(DESKTOP_CLIENT),
            Some((media, text)),
        );
        refused(&send(&api, bad).await, status, code);
    }

    let rows = audit_rows(&h, DELIVERED).await;
    assert_eq!(rows.len(), 2);
    let (actor, target, details) = &rows[0];
    let device_id = signed_in.device_id.unwrap();
    assert_eq!(actor, &format!("user:{ada}"));
    assert_eq!(
        target.as_deref(),
        Some(format!("sip_account:{direct}").as_str())
    );
    assert_eq!(details["device_id"], device_id);
    assert_eq!(
        details["session_id"],
        session_of(&h, &device_id).await.to_string()
    );
    assert_eq!(details["client_id"], "hail-desktop");
    assert_eq!(rows[1].1, Some(format!("sip_account:{shared}")));
    let audit = h.audit_text().await;
    let references: Vec<String> =
        sqlx::query_scalar("select secret_ref from sip_account where secret_ref is not null")
            .fetch_all(&h.pool)
            .await
            .unwrap();
    assert_eq!(references.len(), 2);
    for secret in [PASSWORD, SHARED_PASSWORD, &references[0], &references[1]] {
        assert!(!audit.contains(secret), "the audit log holds a secret");
    }

    let metrics = send(&api, Request::get("/metrics").body(Body::empty()).unwrap()).await;
    assert!(
        metrics
            .raw()
            .contains("hail_credentials_delivered_total 2\n")
    );
    assert!(
        metrics
            .raw()
            .contains("hail_credentials_refused_total{reason=\"invalid_request\"} 2\n")
    );
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unassigned_missing_foreign_and_malformed_accounts_get_the_same_404() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    let bobs = line(&h, "sip:2001@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, bobs, bob, 1).await;
    let unassigned = line(&h, "sip:2002@pbx.example", Some(PASSWORD)).await;
    let access = h.sign_in(ada, None).await.access;
    let foreign = foreign_account(&h).await;

    let mut replies = Vec::new();
    for id in [
        bobs.to_string(),
        unassigned.to_string(),
        Uuid::now_v7().to_string(),
        foreign.to_string(),
        "not-an-account".to_owned(),
        bobs.simple().to_string(),
        "%ff%fe".to_owned(),
    ] {
        replies.push(fetch(&api, &access, id).await);
    }
    let first = &replies[0];
    refused(first, StatusCode::NOT_FOUND, "account_not_found");
    for reply in &replies {
        assert_eq!(reply.status, first.status);
        assert_eq!(reply.raw(), first.raw());
        assert_eq!(reply.headers, first.headers);
    }
    assert_eq!(
        causes(&h).await,
        [
            "not_assigned",
            "not_assigned",
            "account_not_found",
            "account_not_found",
            "invalid_account_id",
            "invalid_account_id",
            "invalid_account_id",
        ]
    );
    let targets: Vec<Option<String>> = audit_rows(&h, DENIED)
        .await
        .into_iter()
        .map(|(_, target, _)| target)
        .collect();
    assert_eq!(targets[3], Some(format!("sip_account:{foreign}")));
    assert!(targets[4..].iter().all(Option::is_none));
    assert!(audit_rows(&h, DELIVERED).await.is_empty());
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn group_assignments_count_only_while_the_user_is_a_member() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    let others = group(&h, "others", &[bob]).await;
    let empty = group(&h, "empty", &[]).await;
    let team = group(&h, "team", &[ada]).await;
    let theirs = line(&h, "sip:2101@pbx.example", Some(PASSWORD)).await;
    assign_group(&h, theirs, others, 1).await;
    assign_group(&h, theirs, empty, 2).await;
    let ours = line(&h, "sip:2102@pbx.example", Some(SHARED_PASSWORD)).await;
    assign_group(&h, ours, team, 3).await;
    let access = h.sign_in(ada, None).await.access;

    refused(
        &fetch(&api, &access, theirs).await,
        StatusCode::NOT_FOUND,
        "account_not_found",
    );
    let response = delivered(&fetch(&api, &access, ours).await);
    assert!(
        response.password.expose() == SHARED_PASSWORD,
        "the delivered password differs from the stored one"
    );
    groups::remove_member(&h.pool, &h.scope, team, ada)
        .await
        .unwrap();
    refused(
        &fetch(&api, &access, ours).await,
        StatusCode::NOT_FOUND,
        "account_not_found",
    );

    assert_eq!(causes(&h).await, ["not_assigned", "not_assigned"]);
    let targets: Vec<Option<String>> = audit_rows(&h, DENIED)
        .await
        .into_iter()
        .map(|(_, target, _)| target)
        .collect();
    assert_eq!(
        targets,
        [
            Some(format!("sip_account:{theirs}")),
            Some(format!("sip_account:{ours}"))
        ]
    );
    assert_eq!(audit_rows(&h, DELIVERED).await.len(), 1);
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_stalled_account_lookup_gets_503_within_the_store_timeout() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let id = line(&h, "sip:2201@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    let mut lock = h.pool.begin().await.unwrap();
    sqlx::query("lock table sip_account in access exclusive mode")
        .execute(&mut *lock)
        .await
        .unwrap();
    let started = Instant::now();
    let reply = tokio::time::timeout(STORE_TIMEOUT * 3, fetch(&api, &access, id))
        .await
        .expect("the account lookup was not bounded by the store timeout");
    assert!(started.elapsed() >= STORE_TIMEOUT);
    refused(&reply, StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    assert_eq!(reply.headers[header::RETRY_AFTER], "5");
    lock.rollback().await.unwrap();
    delivered(&fetch(&api, &access, id).await);
    assert!(causes(&h).await.is_empty());
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn bodies_other_than_an_empty_object_are_refused_and_slow_bodies_get_408() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let id = line(&h, "sip:2301@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    let path = id.to_string();
    let large = format!("{{\"pad\":\"{}\"}}", "x".repeat(2048));
    for (text, status, code) in [
        ("null", StatusCode::BAD_REQUEST, "invalid_body"),
        ("[]", StatusCode::BAD_REQUEST, "invalid_body"),
        ("{} {}", StatusCode::BAD_REQUEST, "invalid_body"),
        (
            large.as_str(),
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
        ),
    ] {
        let body = Some(("application/json", text));
        let reply = send(
            &api,
            request("POST", &access, &path, Some(DESKTOP_CLIENT), body),
        )
        .await;
        refused(&reply, status, code);
    }

    let (address, mut servers) = tokens_support::serve_router(api.clone()).await;
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST {} HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {access}\r\nhail-client: {DESKTOP_CLIENT}\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{{",
        uri(&path)
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut response = vec![0; 2048];
    let read = tokio::time::timeout(Duration::from_secs(20), stream.read(&mut response))
        .await
        .expect("the server kept waiting for the body")
        .unwrap();
    let text = String::from_utf8_lossy(&response[..read]).to_string();
    assert!(
        text.starts_with("HTTP/1.1 408"),
        "{}",
        text.lines().next().unwrap_or_default()
    );
    assert!(text.contains("body_timeout"));
    assert!(!text.contains(PASSWORD));
    servers.shut_down(Duration::from_secs(1)).await;
    assert!(audit_rows(&h, DELIVERED).await.is_empty());
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_served_routers_apply_the_credentials_section_and_export_its_metrics() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let id = line(&h, "sip:2401@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    let dir = tempfile::tempdir().unwrap();
    let load = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        let env = BTreeMap::from([("HAIL_DATABASE_URL".to_owned(), h.database.url.clone())]);
        Config::load(Some(&path), &env).unwrap()
    };
    let separate = load(
        "separate.toml",
        "[server]\nmetrics_listen = \"127.0.0.1:0\"\n[credentials]\nper_minute = 2\n",
    );
    let routers = serve::routers(
        &separate,
        app_state(h.pool.clone()),
        h.tokens.clone(),
        h.secrets.clone(),
        None,
    );
    for _ in 0..2 {
        delivered(&fetch(&routers.main, &access, id).await);
    }
    let limited = fetch(&routers.main, &access, id).await;
    refused(&limited, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    let metrics_request = || Request::get("/metrics").body(Body::empty()).unwrap();
    assert_eq!(
        send(&routers.main, metrics_request()).await.status,
        StatusCode::NOT_FOUND
    );
    let metrics = routers.metrics.expect("a metrics router");
    let exported = send(&metrics, metrics_request()).await;
    assert!(
        exported
            .raw()
            .contains("hail_credentials_delivered_total 2\n")
    );
    assert!(
        exported
            .raw()
            .contains("hail_credentials_refused_total{reason=\"rate_limited\"} 1\n")
    );

    let shared = load("shared.toml", "[credentials]\nper_minute = 1\n");
    let routers = serve::routers(
        &shared,
        app_state(h.pool.clone()),
        h.tokens.clone(),
        h.secrets.clone(),
        None,
    );
    assert!(routers.metrics.is_none());
    let fresh = h.sign_in(ada, None).await.access;
    delivered(&fetch(&routers.main, &fresh, id).await);
    let limited = fetch(&routers.main, &fresh, id).await;
    refused(&limited, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    let exported = send(&routers.main, metrics_request()).await;
    assert!(
        exported
            .raw()
            .contains("hail_credentials_delivered_total 1\n")
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn console_sessions_get_403_and_dead_sessions_devices_and_users_get_401() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let names = ["ada", "bob", "cyd", "dan"];
    let mut people = Vec::new();
    for name in names {
        let user = h.user(&format!("{name}@own.test")).await;
        let id = line(&h, &format!("sip:{name}@pbx.example"), Some(PASSWORD)).await;
        assign_user(&h, id, user, 1).await;
        people.push((user, id));
    }
    let (code, verifier) = h.code(people[0].0, "hail-console", None, None).await;
    let console = h
        .post(
            "/oauth/token",
            &code_form("hail-console", &code, &verifier, None),
            None,
        )
        .await;
    let console = issued(&console);
    let id = people[0].1.to_string();
    let reply = send(&api, request("POST", &console.access, &id, None, None)).await;
    refused(&reply, StatusCode::FORBIDDEN, "console_forbidden");
    let denials = audit_rows(&h, DENIED).await;
    assert_eq!(denials.len(), 1);
    assert_eq!(denials[0].2["reason"], "console_session");
    assert_eq!(denials[0].2["device_id"], Value::Null);

    let mut signed_in = Vec::new();
    for (user, _) in &people[1..] {
        signed_in.push(h.sign_in(*user, None).await);
    }
    for (person, issued) in people[1..].iter().zip(&signed_in) {
        delivered(&fetch(&api, &issued.access, person.1).await);
    }
    let session = session_of(&h, signed_in[0].device_id.as_deref().unwrap()).await;
    sessions::revoke(&h.pool, &h.scope, session).await.unwrap();
    let device = Uuid::parse_str(signed_in[1].device_id.as_deref().unwrap()).unwrap();
    devices::revoke(&h.pool, &h.scope, device).await.unwrap();
    users::disable(&h.pool, &h.scope, people[3].0)
        .await
        .unwrap();
    for (person, issued) in people[1..].iter().zip(&signed_in) {
        let reply = fetch(&api, &issued.access, person.1).await;
        assert_invalid_token(&reply);
        refused(&reply, StatusCode::UNAUTHORIZED, "invalid_token");
    }
    assert_eq!(audit_rows(&h, DELIVERED).await.len(), 3);
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn edge_passwordless_and_unusable_accounts_get_409() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let pbx = server(&h, "pbx.example").await;
    let edge = account_with(&h, pbx, "sip:3@pbx.example", CredentialMode::Edge).await;
    let ephemeral = account_with(&h, pbx, "sip:4@pbx.example", CredentialMode::Ephemeral).await;
    let bare = line(&h, "sip:5@pbx.example", None).await;
    let old = server(&h, "old.example").await;
    set_server_settings(&h, old, json!({"transport": "quic"})).await;
    let broken = account(&h, old, "sip:6@old.example").await;
    let nameless = line(&h, "sip:pbx.example", Some(PASSWORD)).await;
    sqlx::query("update sip_account set auth_user = null where id = $1")
        .bind(nameless)
        .execute(&h.pool)
        .await
        .unwrap();
    for id in [edge, ephemeral, broken] {
        store_password(&h, id, PURPOSE_SIP_ACCOUNT, PASSWORD.as_bytes()).await;
    }
    let cases = [
        (edge, "credential_mode_unsupported"),
        (ephemeral, "credential_mode_unsupported"),
        (bare, "no_credentials"),
        (broken, "account_unusable"),
        (nameless, "account_unusable"),
    ];
    for (position, (id, _)) in cases.iter().enumerate() {
        assign_user(&h, *id, ada, position as i32).await;
    }
    let access = h.sign_in(ada, None).await.access;
    for (id, code) in cases {
        refused(&fetch(&api, &access, id).await, StatusCode::CONFLICT, code);
    }
    let expected: Vec<&str> = cases.iter().map(|(_, code)| *code).collect();
    assert_eq!(causes(&h).await, expected);
    assert!(audit_rows(&h, DELIVERED).await.is_empty());
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unreadable_secrets_get_500_and_a_silent_store_gets_503() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let signing = line(&h, "sip:7@pbx.example", None).await;
    store_password(&h, signing, PURPOSE_SIGNING_KEY, PASSWORD.as_bytes()).await;
    let binary = line(&h, "sip:8@pbx.example", None).await;
    store_password(&h, binary, PURPOSE_SIP_ACCOUNT, &[0xff, 0xfe, 0x00]).await;
    let damaged = line(&h, "sip:9@pbx.example", None).await;
    let reference = store_password(&h, damaged, PURPOSE_SIP_ACCOUNT, PASSWORD.as_bytes()).await;
    common::secrets::flip_byte(&h.pool, reference.parse().unwrap(), "ciphertext", "0").await;
    let hanging = line(&h, "sip:10@pbx.example", Some(PASSWORD)).await;
    for (position, id) in [signing, binary, damaged, hanging].into_iter().enumerate() {
        assign_user(&h, id, ada, position as i32).await;
    }
    let access = h.sign_in(ada, None).await.access;
    for id in [signing, binary, damaged] {
        let reply = fetch(&api, &access, id).await;
        refused(&reply, StatusCode::INTERNAL_SERVER_ERROR, "internal");
    }

    let silent = api_with(&h, &CredentialsConfig::default(), Arc::new(HangingStore));
    let started = Instant::now();
    let reply = tokio::time::timeout(STORE_TIMEOUT * 3, fetch(&silent, &access, hanging))
        .await
        .expect("reading the secret was not bounded by the store timeout");
    assert!(started.elapsed() >= STORE_TIMEOUT);
    assert!(started.elapsed() < STORE_TIMEOUT * 3);
    refused(&reply, StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    assert!(reply.headers.contains_key(header::RETRY_AFTER));
    assert!(audit_rows(&h, DELIVERED).await.is_empty());
    assert!(causes(&h).await.is_empty());
    drop((api, silent));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_delivery_that_cannot_be_audited_is_withheld() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let id = line(&h, "sip:11@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    break_delivery_audit(&h).await;
    let reply = fetch(&api, &access, id).await;
    refused(&reply, StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    assert!(reply.headers.contains_key(header::RETRY_AFTER));
    sqlx::query("drop trigger s9_audit_down on audit_event")
        .execute(&h.pool)
        .await
        .unwrap();
    delivered(&fetch(&api, &access, id).await);
    assert_eq!(audit_rows(&h, DELIVERED).await.len(), 1);
    let metrics = send(&api, Request::get("/metrics").body(Body::empty()).unwrap()).await;
    assert!(
        metrics
            .raw()
            .contains("hail_credentials_refused_total{reason=\"audit_failed\"} 1\n")
    );
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn refused_requests_are_audited_at_a_bounded_rate() {
    let h = Harness::new(4).await;
    let config = CredentialsConfig {
        audited_denials_per_minute: 2,
        ..CredentialsConfig::default()
    };
    let api = api_with(&h, &config, h.secrets.clone());
    let ada = h.user("ada@own.test").await;
    let access = h.sign_in(ada, None).await.access;
    for _ in 0..5 {
        let reply = fetch(&api, &access, Uuid::now_v7()).await;
        refused(&reply, StatusCode::NOT_FOUND, "account_not_found");
    }
    assert_eq!(audit_rows(&h, DENIED).await.len(), 2);
    let metrics = send(&api, Request::get("/metrics").body(Body::empty()).unwrap()).await;
    assert!(
        metrics
            .raw()
            .contains("hail_credentials_unaudited_denials_total 3\n")
    );
    drop(api);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn deliveries_are_limited_to_30_per_session_and_120_per_user() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let id = line(&h, "sip:12@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let mut sessions = Vec::new();
    for _ in 0..5 {
        sessions.push(h.sign_in(ada, None).await.access);
    }
    for access in &sessions[..4] {
        for _ in 0..30 {
            let reply = fetch(&api, access, id).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", outcome(&reply));
        }
        let limited = fetch(&api, access, id).await;
        refused(&limited, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
        let retry: u64 = limited.headers[header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=60).contains(&retry), "{retry}");
    }
    let fresh = fetch(&api, &sessions[4], id).await;
    refused(&fresh, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert_eq!(audit_rows(&h, DELIVERED).await.len(), 120);
    drop(api);
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_deliveries_of_one_account_each_succeed_and_are_audited_once() {
    let h = Harness::new(8).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let id = line(&h, "sip:13@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..16 {
        let (api, access) = (api.clone(), access.clone());
        tasks.spawn(async move { fetch(&api, &access, id).await });
    }
    let mut count = 0;
    while let Some(reply) = tasks.join_next().await {
        let response = delivered(&reply.unwrap());
        assert!(
            response.password.expose() == PASSWORD,
            "the delivered password differs from the stored one"
        );
        count += 1;
    }
    assert_eq!(count, 16);
    assert_eq!(audit_rows(&h, DELIVERED).await.len(), 16);
    drop(api);
    h.finish().await;
}
