mod admin_sip_support;
mod admin_support;
mod common;
mod isolation_support;
mod sip_check_support;
mod tokens_support;

use std::time::Duration;

use admin_sip_support::{Admin, SERVERS, path, server_body};
use admin_support::{assert_problem, demoted, request, unsafe_headers};
use axum::http::{Method, StatusCode, header};
use hail_server::admin::{
    SIP_SERVER_CHECK_PATH, SIP_SERVER_CHECKED, SIP_SERVERS_CHECK_PATH, permissions,
};
use hail_server::store::admin_roles::AdminRole;
use isolation_support::foreign_organisation;
use serde_json::{Value, json};
use sip_check_support::{DOMAIN, FORM, Registrar, check_body, checking};
use tokens_support::send;
use uuid::Uuid;

async fn checked_events(a: &Admin) -> Vec<(String, Value)> {
    sqlx::query_as(
        "select target, details from audit_event where org_id = $1 and action = $2 order by at, id",
    )
    .bind(a.h.scope.org_id())
    .bind(SIP_SERVER_CHECKED)
    .fetch_all(&a.h.pool)
    .await
    .unwrap()
}

async fn post(a: &Admin, path: &str, body: Option<&Value>) -> tokens_support::Reply {
    a.call(Method::POST, path, body, None, None).await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_check_answers_in_codes_is_audited_without_addresses_and_is_limited() {
    for path in [SIP_SERVERS_CHECK_PATH, SIP_SERVER_CHECK_PATH] {
        assert!(
            permissions()
                .iter()
                .any(|p| p.method == Method::POST && p.path == path && p.role == AdminRole::Admin),
            "{path}"
        );
    }
    let a = checking(3, true).await;
    let registrar = Registrar::start(Duration::ZERO).await;
    let body = check_body(registrar.port);

    let anonymous = send(
        &a.router,
        request(Method::POST, FORM, &unsafe_headers("x=1", None)),
    )
    .await;
    assert_problem(&anonymous, StatusCode::UNAUTHORIZED, "unauthenticated");
    let user = demoted(&a.h, "bob@own.test").await;
    let refused = send(
        &a.router,
        request(Method::POST, FORM, &unsafe_headers(&user, None)),
    )
    .await;
    assert_problem(&refused, StatusCode::FORBIDDEN, "forbidden");
    let no_csrf = send(
        &a.router,
        request(Method::POST, FORM, &unsafe_headers(&a.console.cookie, None)),
    )
    .await;
    assert_problem(&no_csrf, StatusCode::FORBIDDEN, "csrf_invalid");
    assert_eq!(registrar.hits(), 0);

    let reply = post(&a, FORM, Some(&body)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(reply.body["domain"], DOMAIN);
    assert_eq!(reply.body["effective_transport"], "udp");
    assert_eq!(reply.body["resolution"]["method"], "explicit_port");
    assert_eq!(reply.body["targets"].as_array().unwrap().len(), 3);
    let udp = &reply.body["targets"][0];
    assert_eq!(udp["transport"], "udp");
    assert_eq!(
        udp["register"],
        json!({"outcome": "answered", "status": 401, "class": "challenge"})
    );
    assert_eq!(reply.body["targets"][1]["options"]["outcome"], "refused");
    assert_eq!(reply.body["overall"], "degraded");
    assert!(reply.body["checked_at"].is_string());

    let mut fields = server_body("Lab PBX", DOMAIN);
    fields["port"] = json!(registrar.port);
    fields["transport"] = json!("udp");
    fields["srtp"] = json!("off");
    let server = a.create(SERVERS, &fields).await;
    let saved = format!("{}/check", path(SERVERS, &server));
    let reply = post(&a, &saved, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(reply.body["targets"][0]["register"]["status"], 401);

    let events = checked_events(&a).await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].0, format!("sip_domain:{DOMAIN}"));
    assert_eq!(
        events[1].0,
        format!("sip_server:{}", server["id"].as_str().unwrap())
    );
    assert_eq!(
        events[0].1["params"],
        json!({"transport": "udp", "overall": "degraded", "targets": "3", "advice": ""})
    );
    assert_eq!(events[1].1["params"]["server"], "Lab PBX");
    let stored = a.audit().await;
    assert!(!stored.contains("127.0.0.1"), "{stored}");
    assert!(
        !stored.contains(&format!(":{}", registrar.port)),
        "{stored}"
    );

    let unknown = post(&a, &format!("{SERVERS}/{}/check", Uuid::now_v7()), None).await;
    assert_problem(&unknown, StatusCode::NOT_FOUND, "not_found");
    let foreign = foreign_organisation(&a.h.pool).await;
    let elsewhere = post(&a, &format!("{SERVERS}/{}/check", foreign.server), None).await;
    assert_problem(&elsewhere, StatusCode::NOT_FOUND, "not_found");
    for (field, value) in [
        ("port", json!(0)),
        ("domain", json!("pbx/x")),
        ("registrar", json!("x")),
    ] {
        let mut wrong = body.clone();
        wrong[field] = value;
        let invalid = post(&a, FORM, Some(&wrong)).await;
        assert_problem(
            &invalid,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        );
    }

    assert_eq!(post(&a, FORM, Some(&body)).await.status, StatusCode::OK);
    let limited = post(&a, FORM, Some(&body)).await;
    assert_problem(&limited, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    let retry = limited.body["retry_after_seconds"].as_u64().unwrap();
    assert!((1..=60).contains(&retry), "{retry}");
    assert_eq!(
        limited.headers[header::RETRY_AFTER],
        retry.to_string().as_str()
    );
    assert_eq!(checked_events(&a).await.len(), 3);
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_organisation_runs_two_checks_at_once_and_guards_private_targets() {
    let a = checking(10, true).await;
    let slow = Registrar::start(Duration::from_millis(800)).await;
    let body = check_body(slow.port);
    let (first, second, third) = tokio::join!(
        post(&a, FORM, Some(&body)),
        post(&a, FORM, Some(&body)),
        post(&a, FORM, Some(&body)),
    );
    let mut statuses = [first.status, second.status, third.status];
    statuses.sort();
    assert_eq!(
        statuses,
        [
            StatusCode::OK,
            StatusCode::OK,
            StatusCode::TOO_MANY_REQUESTS
        ]
    );
    a.finish().await;

    let guarded = checking(10, false).await;
    let registrar = Registrar::start(Duration::ZERO).await;
    let reply = post(&guarded, FORM, Some(&check_body(registrar.port))).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    for target in reply.body["targets"].as_array().unwrap() {
        assert_eq!(target["options"]["outcome"], "blocked_by_guard");
    }
    assert_eq!(reply.body["advice"][0]["code"], "guard_blocked");
    assert_eq!(registrar.hits(), 0);
    let events = checked_events(&guarded).await;
    assert_eq!(events[0].1["params"]["advice"], "guard_blocked");
    guarded.finish().await;
}
