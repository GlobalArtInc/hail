mod admin_support;
mod common;
mod tokens_support;

use admin_support::{Console, admin, assert_problem, sign_in, unsafe_headers};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_server::admin::{
    POLICY_GROUP_PATH, POLICY_GROUP_PREVIEW_PATH, POLICY_ORG_PATH, POLICY_ORG_PREVIEW_PATH,
};
use hail_server::store::groups::{self, GroupSource};
use hail_server::store::policies::{self, PolicyScope};
use hail_server::tokens::{TokenService, TokenSettings};
use serde_json::{Value, json};
use tokens_support::{Harness, Reply, limits, router, send, settings};
use uuid::Uuid;

async fn call(
    h: &Harness,
    console: &Console,
    method: Method,
    path: &str,
    etag: Option<&str>,
    body: Option<Value>,
) -> Reply {
    let mut headers = unsafe_headers(&console.cookie, Some(&console.csrf));
    if let Some(etag) = etag {
        headers.push(("if-match", etag));
    }
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    let body = match body {
        Some(body) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    send(&h.router, builder.body(body).unwrap()).await
}

async fn etag_of(h: &Harness, console: &Console, path: &str) -> String {
    let current = call(h, console, Method::GET, path, None, None).await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.summary());
    current.body["etag"].as_str().unwrap().to_owned()
}

async fn put(h: &Harness, console: &Console, body: Value) -> Reply {
    let etag = etag_of(h, console, POLICY_ORG_PATH).await;
    call(
        h,
        console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some(&etag),
        Some(body),
    )
    .await
}

async fn stored(h: &Harness) -> (Value, Vec<String>, i64) {
    sqlx::query_as("select settings, locked_keys, version from policy where org_id = $1")
        .bind(h.scope.org_id())
        .fetch_one(&h.pool)
        .await
        .unwrap()
}

async fn audited(h: &Harness) -> Vec<Value> {
    sqlx::query_scalar(
        "select details -> 'diff' from audit_event where org_id = $1 \
         and action = 'policy.updated' order by at, id",
    )
    .bind(h.scope.org_id())
    .fetch_all(&h.pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_save_keeps_the_keys_and_locks_the_api_does_not_show() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let operator = json!({
        "recording": "always",
        "manual_accounts": "allow_domains",
        "manual_account_domains": ["own.test"],
        "codecs": {"mobile_wifi": {"audio": ["pcmu"]}, "desktop": {"audio": ["opus"]}}
    });
    let locks = ["recording", "codecs.mobile_wifi", "codecs"].map(str::to_owned);
    policies::upsert(&h.pool, &h.scope, PolicyScope::Org, &operator, &locks)
        .await
        .unwrap();

    let body = json!({
        "settings": {"manual_accounts": "allow_domains", "max_accounts": 4},
        "locked_keys": ["max_accounts"]
    });
    let preview = call(
        &h,
        &console,
        Method::POST,
        POLICY_ORG_PREVIEW_PATH,
        None,
        Some(body.clone()),
    )
    .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.summary());
    assert_eq!(
        preview.body["effective"]["codecs.desktop.audio"]["locked_by"],
        json!({"type": "org"})
    );
    let saved = put(&h, &console, body).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());
    assert_eq!(
        saved.body["settings"],
        json!({"manual_accounts": "allow_domains", "max_accounts": 4})
    );
    let (settings, locked_keys, _) = stored(&h).await;
    assert_eq!(
        settings,
        json!({
            "recording": "always",
            "manual_accounts": "allow_domains",
            "manual_account_domains": ["own.test"],
            "max_accounts": 4,
            "codecs": {"mobile_wifi": {"audio": ["pcmu"]}}
        })
    );
    assert_eq!(
        locked_keys,
        ["recording", "codecs.mobile_wifi", "codecs", "max_accounts"]
    );
    assert_eq!(
        saved.body["locked_keys"],
        json!(["codecs.desktop.audio", "max_accounts"])
    );
    let diff = &audited(&h).await[0];
    let fields: Vec<&str> = diff
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        ["codecs.desktop.audio", "max_accounts", "locked_keys"]
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn saving_the_same_layer_again_keeps_its_version_and_audits_nothing() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let body = json!({"settings": {"max_accounts": 2}, "locked_keys": ["max_accounts"]});
    let first = put(&h, &console, body.clone()).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.summary());
    let again = put(&h, &console, body).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.summary());
    assert_eq!(again.body["etag"], first.body["etag"]);
    assert_eq!(again.body["locked_keys"], json!(["max_accounts"]));
    assert_eq!(stored(&h).await.2, 1);
    assert_eq!(audited(&h).await.len(), 1);

    let sales = groups::create(&h.pool, &h.scope, "Sales", GroupSource::Local)
        .await
        .unwrap();
    let path = POLICY_GROUP_PATH.replace("{id}", &sales.id.to_string());
    let etag = etag_of(&h, &console, &path).await;
    let empty = json!({"settings": {}, "locked_keys": []});
    let reply = call(&h, &console, Method::PUT, &path, Some(&etag), Some(empty)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(reply.body["etag"], etag.as_str());
    let groups: i64 =
        sqlx::query_scalar("select count(*) from policy where org_id = $1 and scope = 'group'")
            .bind(h.scope.org_id())
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert_eq!(groups, 0);
    assert_eq!(audited(&h).await.len(), 1);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_missing_layer_and_a_stale_etag_are_reported_before_a_bad_body() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let invalid = json!({"settings": {"max_accounts": 101}, "locked_keys": []});
    let stale = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some("\"policy-org-7\""),
        Some(invalid.clone()),
    )
    .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let nobody = Uuid::now_v7().to_string();
    for (method, path, etag) in [
        (Method::PUT, POLICY_GROUP_PATH, Some("*")),
        (Method::POST, POLICY_GROUP_PREVIEW_PATH, None),
    ] {
        let path = path.replace("{id}", &nobody);
        let reply = call(&h, &console, method, &path, etag, Some(invalid.clone())).await;
        assert_problem(&reply, StatusCode::NOT_FOUND, "not_found");
    }
    let etag = etag_of(&h, &console, POLICY_ORG_PATH).await;
    let current = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some(&etag),
        Some(invalid),
    )
    .await;
    assert_problem(
        &current,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_default_session_lifetime_is_the_one_the_server_enforces() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let shorter = TokenSettings {
        session_lifetime: time::Duration::days(90),
        ..settings()
    };
    let tokens =
        TokenService::new(h.pool.clone(), shorter, h.clock.clone(), h.secrets.clone()).unwrap();
    let served = router(h.pool.clone(), tokens, limits(10_000, 100_000));
    let request = Request::builder()
        .uri(POLICY_ORG_PATH)
        .header("cookie", &console.cookie)
        .body(Body::empty())
        .unwrap();
    let reply = send(&served, request).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(
        reply.body["effective"]["session_lifetime_days"],
        json!({"value": 90, "source": {"type": "default"}, "locked_by": null})
    );
    h.finish().await;
}
