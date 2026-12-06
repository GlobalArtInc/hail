mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use admin_sip_support::{ACCOUNTS, Admin, SERVERS, field_errors, path, server_body};
use admin_support::assert_problem;
use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};

fn with(mut body: Value, changes: Value) -> Value {
    for (name, value) in changes.as_object().unwrap() {
        body[name] = value.clone();
    }
    body
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_sip_server_is_created_read_and_listed_with_its_etag() {
    let a = Admin::new().await;
    let body = with(
        server_body("Main PBX", "pbx.own.test"),
        json!({
            "port": 5061,
            "outbound_proxy": "sips:edge.own.test;lr",
            "ca_pins": ["sha256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="],
            "keepalive": 30,
            "nat": {"mode": "stun", "urls": ["stun:stun.own.test:3478"]},
            "voicemail_number": "*97"
        }),
    );
    let created = a.create(SERVERS, &body).await;
    for (name, value) in body.as_object().unwrap() {
        assert_eq!(&created[name], value, "{name}");
    }
    assert_eq!(created["account_count"], 0);
    let read = a.get(&path(SERVERS, &created)).await;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.body, created);
    assert_eq!(
        read.headers[header::ETAG],
        created["etag"].as_str().unwrap()
    );

    for label in ["beta", "Alpha", "gamma"] {
        a.server(label, &format!("{}.own.test", label.to_lowercase()))
            .await;
    }
    let first = a.get(&format!("{SERVERS}?limit=2")).await;
    assert_eq!(first.body["total"], 4);
    let labels = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(labels(&first.body), ["Alpha", "beta"]);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let second = a.get(&format!("{SERVERS}?limit=2&cursor={cursor}")).await;
    assert_eq!(labels(&second.body), ["gamma", "Main PBX"]);
    assert!(second.body["next_cursor"].is_null());
    let bad = a.get(&format!("{SERVERS}?cursor=x&limit=0")).await;
    assert_problem(&bad, StatusCode::UNPROCESSABLE_ENTITY, "validation_failed");
    assert_eq!(
        a.get(&format!("{SERVERS}/nothing")).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(a.audit().await.contains("sip_server.created"));
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn field_limits_and_the_stage_one_credential_mode_are_enforced() {
    let a = Admin::new().await;
    let base = server_body("Edge", "pbx.own.test");
    let accepted = with(
        base.clone(),
        json!({"port": 65535, "register_expires": 86400, "keepalive": 5}),
    );
    a.create(SERVERS, &accepted).await;
    let accepted = with(
        base.clone(),
        json!({"port": 1, "register_expires": 60, "keepalive": 300}),
    );
    a.create(SERVERS, &accepted).await;
    let longest = format!("stun:{}", "a".repeat(507));
    let accepted = with(
        base.clone(),
        json!({"nat": {"mode": "stun", "urls": [longest]}}),
    );
    a.create(SERVERS, &accepted).await;
    let stun = |urls: Value| json!({"nat": {"mode": "stun", "urls": urls}});
    let cases = [
        (stun(json!(["stun:a\u{0}b"])), "nat.urls", "invalid"),
        (
            stun(json!(["stun:ok.test", "stun:a\u{7}b"])),
            "nat.urls",
            "invalid",
        ),
        (stun(json!([format!("{longest}a")])), "nat.urls", "too_long"),
        (stun(json!(["stun:ok.test", 1])), "nat.urls", "invalid"),
        (
            json!({"ca_pins": [format!("sha256:{}", "A".repeat(58))]}),
            "ca_pins.0",
            "too_long",
        ),
        (json!({"port": 65536}), "port", "out_of_range"),
        (json!({"port": 0}), "port", "out_of_range"),
        (
            json!({"register_expires": 59}),
            "register_expires",
            "out_of_range",
        ),
        (
            json!({"register_expires": 86401}),
            "register_expires",
            "out_of_range",
        ),
        (json!({"keepalive": 4}), "keepalive", "out_of_range"),
        (json!({"keepalive": 301}), "keepalive", "out_of_range"),
        (json!({"domain": "https://x"}), "domain", "invalid"),
        (json!({"domain": "  "}), "domain", "required"),
        (json!({"label": "x".repeat(129)}), "label", "too_long"),
        (json!({"registrar": "a b"}), "registrar", "invalid"),
        (
            json!({"outbound_proxy": "http://p"}),
            "outbound_proxy",
            "invalid",
        ),
        (json!({"ca_pins": ["sha256:abc"]}), "ca_pins.0", "invalid"),
        (
            json!({"nat": {"mode": "stun", "urls": []}}),
            "nat.urls",
            "required",
        ),
        (
            json!({"nat": {"mode": "none", "urls": ["stun:ok.test"]}}),
            "nat.urls",
            "invalid",
        ),
        (
            json!({"nat": {"mode": "turn", "urls": []}}),
            "nat.mode",
            "invalid",
        ),
        (
            json!({"nat": {"mode": "none", "urls": [], "user": "x"}}),
            "nat.user",
            "unknown",
        ),
        (
            json!({"voicemail_number": "97a"}),
            "voicemail_number",
            "invalid",
        ),
        (json!({"transport": "sctp"}), "transport", "invalid"),
        (
            json!({"credential_mode": "edge"}),
            "credential_mode",
            "invalid",
        ),
        (
            json!({"credential_mode": "ephemeral"}),
            "credential_mode",
            "invalid",
        ),
        (json!({"dial_plan": []}), "dial_plan", "unknown"),
    ];
    for (change, field, code) in cases {
        let reply = a
            .call(
                Method::POST,
                SERVERS,
                Some(&with(base.clone(), change.clone())),
                None,
                None,
            )
            .await;
        assert_problem(
            &reply,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        );
        assert_eq!(
            field_errors(&reply),
            [(field.to_owned(), code.to_owned())],
            "{change}"
        );
    }
    let mut missing = base.clone();
    missing.as_object_mut().unwrap().remove("port");
    let reply = a
        .call(Method::POST, SERVERS, Some(&missing), None, None)
        .await;
    assert_eq!(
        field_errors(&reply),
        [("port".to_owned(), "required".to_owned())]
    );
    let reply = a.call(Method::POST, SERVERS, None, None, None).await;
    assert_problem(&reply, StatusCode::BAD_REQUEST, "bad_request");
    let servers = a.count("select count(*) from sip_server").await;
    assert_eq!(servers, 3);
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn changes_need_the_current_etag_and_a_new_domain_moves_the_accounts() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let account = a.account(&server, "1001", "first-secret").await;
    let url = path(SERVERS, &server);
    let current = a.get(&url).await.body;
    let changed = with(server_body("Main", "voice.own.test"), json!({"port": 5070}));
    let reply = a.call(Method::PUT, &url, Some(&changed), None, None).await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let reply = a
        .call(Method::PUT, &url, Some(&changed), Some("\"stale\""), None)
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    assert_eq!(a.get(&url).await.body, current);

    let etag = server["etag"].as_str().unwrap();
    let reply = a
        .call(Method::PUT, &url, Some(&changed), Some(etag), None)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(reply.body["domain"], "voice.own.test");
    assert_ne!(reply.body["etag"], server["etag"]);
    let moved = a.get(&path(ACCOUNTS, &account)).await.body;
    assert_eq!(moved["aor"], "sip:1001@voice.own.test");
    assert_ne!(moved["etag"], account["etag"]);
    let audit = a.audit().await;
    assert!(audit.contains("sip_server.updated"));
    assert!(audit.contains(r#""field": "domain""#), "{audit}");
    let reply = a
        .call(Method::PUT, &url, Some(&changed), Some(etag), None)
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_server_with_accounts_is_not_deleted() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let account = a.account(&server, "1001", "first-secret").await;
    let url = path(SERVERS, &server);
    let reply = a.call(Method::DELETE, &url, None, None, None).await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let etag = a.get(&url).await.body["etag"].as_str().unwrap().to_owned();
    let reply = a.call(Method::DELETE, &url, None, Some(&etag), None).await;
    assert_problem(&reply, StatusCode::CONFLICT, "sip_server_in_use");
    let account_etag = account["etag"].as_str().unwrap();
    let reply = a
        .call(
            Method::DELETE,
            &path(ACCOUNTS, &account),
            None,
            Some(account_etag),
            None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    let reply = a.call(Method::DELETE, &url, None, Some(&etag), None).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    assert_eq!(a.get(&url).await.status, StatusCode::NOT_FOUND);
    assert!(a.audit().await.contains("sip_server.deleted"));
    a.finish().await;
}
