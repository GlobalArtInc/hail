mod admin_support;
mod common;
mod tokens_support;

use admin_support::{Console, admin, assert_no_store, assert_problem, sign_in, unsafe_headers};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_server::admin::{
    POLICY_GROUP_PATH, POLICY_ORG_PATH, POLICY_ORG_PREVIEW_PATH, POLICY_USER_PATH,
};
use hail_server::api::PROFILE_PATH;
use hail_server::store::groups::{self, GroupSource};
use serde_json::{Value, json};
use tokens_support::{DESKTOP_CLIENT, Harness, Reply, send};
use uuid::Uuid;

fn path(template: &str, id: impl std::fmt::Display) -> String {
    template.replace("{id}", &id.to_string())
}

fn build(
    console: &Console,
    method: Method,
    path: &str,
    etag: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut headers = unsafe_headers(&console.cookie, Some(&console.csrf));
    if let Some(etag) = etag {
        headers.push(("if-match", etag));
    }
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn call(
    h: &Harness,
    console: &Console,
    method: Method,
    path: &str,
    etag: Option<&str>,
    body: Option<Value>,
) -> Reply {
    send(&h.router, build(console, method, path, etag, body)).await
}

async fn get(h: &Harness, console: &Console, path: &str) -> Reply {
    call(h, console, Method::GET, path, None, None).await
}

async fn put(h: &Harness, console: &Console, path: &str, body: Value) -> Reply {
    let current = get(h, console, path).await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.summary());
    let etag = current.body["etag"].as_str().unwrap().to_owned();
    call(h, console, Method::PUT, path, Some(&etag), Some(body)).await
}

fn layer(settings: Value, locked: &[&str]) -> Value {
    json!({"settings": settings, "locked_keys": locked})
}

async fn version(h: &Harness) -> Vec<(String, i64)> {
    sqlx::query_as("select scope, version from policy order by scope, scope_id")
        .fetch_all(&h.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_layer_is_saved_only_against_its_current_etag() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;

    let empty = get(&h, &console, POLICY_ORG_PATH).await;
    assert_eq!(empty.status, StatusCode::OK, "{}", empty.summary());
    assert_no_store(&empty);
    assert_eq!(empty.body["settings"], json!({}));
    assert_eq!(empty.body["scope"], json!({"type": "org"}));
    assert_eq!(empty.body["effective"]["max_accounts"]["value"], 0);
    let first = empty.body["etag"].as_str().unwrap().to_owned();
    assert_eq!(empty.headers[header::ETAG], first.as_str());

    let body = layer(
        json!({"max_accounts": 3, "auto_update": "paused"}),
        &["auto_update"],
    );
    let missing = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        None,
        Some(body.clone()),
    )
    .await;
    assert_problem(
        &missing,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let wrong = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some("\"policy-org-7\""),
        Some(body.clone()),
    )
    .await;
    assert_problem(
        &wrong,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    assert!(version(&h).await.is_empty());

    let saved = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some(&first),
        Some(body.clone()),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());
    assert_no_store(&saved);
    assert_eq!(
        saved.body["locked_keys"],
        json!(["auto_update", "allowed_versions"])
    );
    assert_eq!(saved.body["effective"]["auto_update"]["value"], "paused");
    let second = saved.body["etag"].as_str().unwrap().to_owned();
    assert_ne!(second, first);
    assert_eq!(saved.headers[header::ETAG], second.as_str());

    let stale = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some(&first),
        Some(layer(json!({}), &[])),
    )
    .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let read = get(&h, &console, POLICY_ORG_PATH).await;
    assert_eq!(
        read.body["settings"],
        json!({"max_accounts": 3, "auto_update": "paused"})
    );
    assert_eq!(read.body["etag"], second.as_str());

    let audit: Vec<(String, String, Value)> =
        sqlx::query_as("select actor, coalesce(target, ''), details from audit_event where action = 'policy.updated'")
            .fetch_all(&h.pool)
            .await
            .unwrap();
    assert_eq!(audit.len(), 1);
    let (actor, target, details) = &audit[0];
    assert_eq!(actor, &format!("user:{ada}"));
    assert_eq!(target, "policy:org");
    assert!(Uuid::parse_str(details["request_id"].as_str().unwrap()).is_ok());
    let fields: Vec<&str> = details["diff"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["max_accounts", "auto_update", "locked_keys"]);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_saves_of_a_new_layer_let_exactly_one_through() {
    let h = Harness::new(8).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let etag = get(&h, &console, POLICY_ORG_PATH).await.body["etag"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut tasks = tokio::task::JoinSet::new();
    for limit in 1..=6 {
        let router = h.router.clone();
        let body = layer(json!({ "max_accounts": limit }), &[]);
        let request = build(
            &console,
            Method::PUT,
            POLICY_ORG_PATH,
            Some(&etag),
            Some(body),
        );
        tasks.spawn(async move { send(&router, request).await });
    }
    let replies = tasks.join_all().await;
    let saved = replies
        .iter()
        .filter(|reply| reply.status == StatusCode::OK)
        .count();
    let refused = replies
        .iter()
        .filter(|reply| reply.status == StatusCode::PRECONDITION_FAILED)
        .count();
    assert_eq!(
        (saved, refused),
        (1, 5),
        "{:?}",
        replies.iter().map(Reply::summary).collect::<Vec<_>>()
    );
    assert_eq!(version(&h).await, [("org".to_owned(), 1)]);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_user_layer_merges_organisation_groups_and_user() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let ana = h.user("ana@own.test").await;
    let console = sign_in(&h, ada).await;
    let sales = groups::create(&h.pool, &h.scope, "Sales", GroupSource::Local)
        .await
        .unwrap();
    groups::add_member(&h.pool, &h.scope, sales.id, ana)
        .await
        .unwrap();

    let org = put(
        &h,
        &console,
        POLICY_ORG_PATH,
        layer(
            json!({"srtp_required": true, "max_accounts": 3}),
            &["srtp_required"],
        ),
    )
    .await;
    assert_eq!(org.status, StatusCode::OK, "{}", org.summary());
    let group = put(
        &h,
        &console,
        &path(POLICY_GROUP_PATH, sales.id),
        layer(
            json!({"session_lifetime_days": 30, "srtp_required": false}),
            &[],
        ),
    )
    .await;
    assert_eq!(group.status, StatusCode::OK, "{}", group.summary());
    assert_eq!(
        group.body["ignored"],
        json!([{"key": "srtp_required", "locked_by": {"type": "org"}}])
    );
    assert_eq!(group.body["settings"]["srtp_required"], false);

    let user = put(
        &h,
        &console,
        &path(POLICY_USER_PATH, ana),
        layer(
            json!({"max_accounts": 0, "srtp_required": false, "offline_grace_days": null}),
            &[],
        ),
    )
    .await;
    assert_eq!(user.status, StatusCode::OK, "{}", user.summary());
    let body = &user.body;
    assert_eq!(
        body["settings"],
        json!({"max_accounts": 0, "srtp_required": false})
    );
    let ana_scope = json!({"type": "user", "id": ana.to_string(), "name": "ana@own.test"});
    let sales_scope = json!({"type": "group", "id": sales.id.to_string(), "name": "Sales"});
    assert_eq!(body["scope"], ana_scope);
    let effective = &body["effective"];
    assert_eq!(effective["max_accounts"]["value"], 0);
    assert_eq!(effective["max_accounts"]["source"], ana_scope);
    assert_eq!(effective["srtp_required"]["value"], true);
    assert_eq!(
        effective["srtp_required"]["locked_by"],
        json!({"type": "org"})
    );
    assert_eq!(effective["session_lifetime_days"]["value"], 30);
    assert_eq!(effective["session_lifetime_days"]["source"], sales_scope);
    assert_eq!(
        effective["offline_grace_days"]["source"],
        json!({"type": "default"})
    );
    assert_eq!(
        body["ignored"],
        json!([{"key": "srtp_required", "locked_by": {"type": "org"}}])
    );

    let app = h.sign_in(ana, None).await;
    let profile = send(
        &h.router,
        Request::builder()
            .uri(PROFILE_PATH)
            .header(header::AUTHORIZATION, format!("Bearer {}", app.access))
            .header("Hail-Client", DESKTOP_CLIENT)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(profile.status, StatusCode::OK, "{}", profile.summary());
    let policy = &profile.body["policy"];
    assert_eq!(policy["max_accounts"], 0);
    assert_eq!(policy["srtp_required"], true);
    assert_eq!(policy["session_lifetime_days"], 30);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_locked_view_only_holds_over_a_lower_layer_and_reaches_the_profile() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let ana = h.user("ana@own.test").await;
    let console = sign_in(&h, ada).await;

    let org = put(
        &h,
        &console,
        POLICY_ORG_PATH,
        layer(
            json!({"manual_accounts": "view_only"}),
            &["manual_accounts"],
        ),
    )
    .await;
    assert_eq!(org.status, StatusCode::OK, "{}", org.summary());
    assert_eq!(org.body["settings"]["manual_accounts"], "view_only");
    let user = put(
        &h,
        &console,
        &path(POLICY_USER_PATH, ana),
        layer(json!({"manual_accounts": "allow"}), &[]),
    )
    .await;
    assert_eq!(user.status, StatusCode::OK, "{}", user.summary());
    let effective = &user.body["effective"]["manual_accounts"];
    assert_eq!(effective["value"], "view_only");
    assert_eq!(effective["locked_by"], json!({"type": "org"}));
    assert_eq!(
        user.body["ignored"],
        json!([{"key": "manual_accounts", "locked_by": {"type": "org"}}])
    );

    let app = h.sign_in(ana, None).await;
    let profile = send(
        &h.router,
        Request::builder()
            .uri(PROFILE_PATH)
            .header(header::AUTHORIZATION, format!("Bearer {}", app.access))
            .header("Hail-Client", DESKTOP_CLIENT)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(profile.status, StatusCode::OK, "{}", profile.summary());
    assert_eq!(profile.body["policy"]["manual_accounts"], "view_only");
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn preview_computes_the_layer_and_saves_nothing() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let saved = put(
        &h,
        &console,
        POLICY_ORG_PATH,
        layer(json!({"offline_grace_days": 14}), &[]),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());
    let audit_before: i64 = sqlx::query_scalar("select count(*) from audit_event")
        .fetch_one(&h.pool)
        .await
        .unwrap();

    let draft = layer(
        json!({"codecs.desktop.audio": ["g722"], "offline_grace_days": 30}),
        &["codecs.desktop.audio"],
    );
    let preview = call(
        &h,
        &console,
        Method::POST,
        POLICY_ORG_PREVIEW_PATH,
        None,
        Some(draft),
    )
    .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.summary());
    assert_no_store(&preview);
    assert_eq!(
        preview.body["effective"]["codecs.desktop.audio"]["value"],
        json!(["g722"])
    );
    assert_eq!(preview.body["effective"]["offline_grace_days"]["value"], 30);
    assert_eq!(preview.body["locked_keys"], json!(["codecs.desktop.audio"]));
    assert_eq!(preview.body["etag"], saved.body["etag"]);

    let read = get(&h, &console, POLICY_ORG_PATH).await;
    assert_eq!(read.body["settings"], json!({"offline_grace_days": 14}));
    assert_eq!(version(&h).await, [("org".to_owned(), 1)]);
    let audit_after: i64 = sqlx::query_scalar("select count(*) from audit_event")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(audit_after, audit_before);

    let invalid = call(
        &h,
        &console,
        Method::POST,
        POLICY_ORG_PREVIEW_PATH,
        None,
        Some(layer(json!({"max_accounts": 101}), &[])),
    )
    .await;
    assert_problem(
        &invalid,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(
        invalid.body["errors"],
        json!([{"field": "settings.max_accounts", "code": "out_of_range"}])
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unknown_targets_and_bad_bodies_change_nothing() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let nobody = Uuid::now_v7();
    for target in [
        path(POLICY_GROUP_PATH, nobody),
        path(POLICY_USER_PATH, nobody),
        path(POLICY_USER_PATH, "not-a-uuid"),
    ] {
        assert_problem(
            &get(&h, &console, &target).await,
            StatusCode::NOT_FOUND,
            "not_found",
        );
        let reply = call(
            &h,
            &console,
            Method::PUT,
            &target,
            Some("\"policy-x-0\""),
            Some(layer(json!({}), &[])),
        )
        .await;
        assert_problem(&reply, StatusCode::NOT_FOUND, "not_found");
        let reply = call(
            &h,
            &console,
            Method::POST,
            &format!("{target}/preview"),
            None,
            Some(layer(json!({}), &[])),
        )
        .await;
        assert_problem(&reply, StatusCode::NOT_FOUND, "not_found");
    }
    let etag = get(&h, &console, POLICY_ORG_PATH).await.body["etag"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut headers = unsafe_headers(&console.cookie, Some(&console.csrf));
    headers.push(("if-match", &etag));
    let mut builder = Request::builder().method(Method::PUT).uri(POLICY_ORG_PATH);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    let not_json = send(
        &h.router,
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{"))
            .unwrap(),
    )
    .await;
    assert_problem(&not_json, StatusCode::BAD_REQUEST, "bad_request");
    let unknown = call(
        &h,
        &console,
        Method::PUT,
        POLICY_ORG_PATH,
        Some(&etag),
        Some(layer(json!({"recording": "always"}), &["codecs"])),
    )
    .await;
    assert_problem(
        &unknown,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(
        unknown.body["errors"],
        json!([
            {"field": "settings.recording", "code": "unknown"},
            {"field": "locked_keys.0", "code": "unknown"}
        ])
    );
    assert!(version(&h).await.is_empty());
    let audit: i64 =
        sqlx::query_scalar("select count(*) from audit_event where action = 'policy.updated'")
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert_eq!(audit, 0);
    h.finish().await;
}
