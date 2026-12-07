mod admin_support;
mod common;
mod tokens_support;

use admin_support::{Console, admin, assert_no_store, assert_problem, sign_in, unsafe_headers};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_server::admin::{METHODS_PATH, ORDER_PATH};
use hail_server::store::auth_methods::{self, MethodRow};
use serde_json::{Value, json};
use tokens_support::{Harness, Reply, send};

const SECRET: &str = "corp-client-secret-value";

const METHOD_WAITERS: &str = "select count(*) from pg_stat_activity \
     where datname = current_database() and wait_event_type = 'Lock' \
     and query like '%auth_method%'";

fn build(
    console: &Console,
    method: Method,
    path: &str,
    etag: Option<&str>,
    body: Value,
) -> Request<Body> {
    let mut headers = unsafe_headers(&console.cookie, Some(&console.csrf));
    if let Some(etag) = etag {
        headers.push(("if-match", etag));
    }
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

async fn call(
    h: &Harness,
    console: &Console,
    method: Method,
    path: &str,
    etag: Option<&str>,
    body: Value,
) -> Reply {
    send(&h.router, build(console, method, path, etag, body)).await
}

async fn list(h: &Harness, console: &Console) -> Reply {
    let reply = send(
        &h.router,
        Request::builder()
            .uri(METHODS_PATH)
            .header("cookie", &console.cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_no_store(&reply);
    reply
}

fn item<'a>(reply: &'a Reply, id: &str) -> &'a Value {
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap()
}

async fn patch(h: &Harness, console: &Console, id: &str, body: Value) -> Reply {
    let etag = item(&list(h, console).await, id)["etag"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("{METHODS_PATH}/{id}");
    call(h, console, Method::PATCH, &path, Some(&etag), body).await
}

async fn corp(h: &Harness, id: &str, position: i32) {
    let corp = MethodRow {
        id: id.to_owned(),
        kind: "oidc".to_owned(),
        label: "Corp".to_owned(),
        enabled: true,
        position,
        config: json!({"client_secret": SECRET, "min_length": 30}),
    };
    auth_methods::create(&h.pool, &h.scope, &corp)
        .await
        .unwrap();
}

async fn setup(h: &Harness, with_corp: bool) -> Console {
    let ada = admin(h, "ada@own.test").await;
    auth_methods::ensure_default_password_method(&h.pool, &h.scope)
        .await
        .unwrap();
    if with_corp {
        corp(h, "corp", 1).await;
    }
    sign_in(h, ada).await
}

async fn enabled(h: &Harness, id: &str) -> bool {
    sqlx::query_scalar("select enabled from auth_method where id = $1")
        .bind(id)
        .fetch_one(&h.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_list_shows_password_settings_and_never_a_stored_secret() {
    let h = Harness::new(4).await;
    let console = setup(&h, true).await;
    let reply = list(&h, &console).await;
    let ids: Vec<&str> = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["local", "corp"]);
    let local = item(&reply, "local");
    assert_eq!(local["type"], "password");
    assert_eq!(
        local["settings"],
        json!({"min_length": 12, "lockout_after": 10, "lockout_minutes": 15})
    );
    assert_eq!(local["user_count"], 1);
    assert!(local["etag"].as_str().unwrap().starts_with('"'));
    assert_eq!(item(&reply, "corp")["settings"], Value::Null);
    assert!(!reply.raw().contains(SECRET) && !reply.raw().contains("client_secret"));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn neither_the_last_enabled_method_nor_the_console_method_can_be_disabled() {
    let h = Harness::new(4).await;
    let console = setup(&h, true).await;
    let corp_off = patch(&h, &console, "corp", json!({"enabled": false})).await;
    assert_eq!(corp_off.status, StatusCode::OK, "{}", corp_off.summary());
    assert_eq!(corp_off.body["enabled"], false);
    assert!(!corp_off.raw().contains(SECRET), "{}", corp_off.raw());
    assert_eq!(
        corp_off.headers[header::ETAG],
        corp_off.body["etag"].as_str().unwrap()
    );

    let before = item(&list(&h, &console).await, "local").clone();
    let refused = patch(&h, &console, "local", json!({"enabled": false})).await;
    assert_problem(&refused, StatusCode::CONFLICT, "last_auth_method");
    assert!(enabled(&h, "local").await);
    assert_eq!(item(&list(&h, &console).await, "local"), &before);

    let corp_on = patch(&h, &console, "corp", json!({"enabled": true})).await;
    assert_eq!(corp_on.status, StatusCode::OK, "{}", corp_on.summary());
    let local_off = patch(&h, &console, "local", json!({"enabled": false})).await;
    assert_problem(&local_off, StatusCode::CONFLICT, "console_sign_in_method");
    assert!(enabled(&h, "local").await);
    let relabelled = patch(&h, &console, "local", json!({"label": "Staff"})).await;
    assert_eq!(
        relabelled.status,
        StatusCode::OK,
        "{}",
        relabelled.summary()
    );
    let audit: Vec<Value> = sqlx::query_scalar(
        "select details from audit_event where action = 'method.updated' order by at, id",
    )
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert_eq!(audit.len(), 3);
    assert!(!h.audit_text().await.contains(SECRET));
    assert_eq!(
        audit[1]["diff"],
        json!([{"field": "enabled", "before": false, "after": true}])
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_disables_of_the_last_two_methods_let_exactly_one_through() {
    let h = Harness::new(8).await;
    let console = setup(&h, true).await;
    corp(&h, "corp2", 2).await;
    sqlx::query("update auth_method set enabled = false where id = 'local'")
        .execute(&h.pool)
        .await
        .unwrap();
    let listed = list(&h, &console).await;
    let mut holder = h.database.connection().await;
    sqlx::query("begin").execute(&mut holder).await.unwrap();
    sqlx::query("select id from auth_method where org_id = $1 for update")
        .bind(h.scope.org_id())
        .execute(&mut holder)
        .await
        .unwrap();
    let mut tasks = tokio::task::JoinSet::new();
    for id in ["corp", "corp2"] {
        let etag = item(&listed, id)["etag"].as_str().unwrap();
        let path = format!("{METHODS_PATH}/{id}");
        let request = build(
            &console,
            Method::PATCH,
            &path,
            Some(etag),
            json!({"enabled": false}),
        );
        let router = h.router.clone();
        tasks.spawn(async move { send(&router, request).await });
    }
    let mut waiting: i64 = 0;
    for _ in 0..1000 {
        waiting = sqlx::query_scalar(METHOD_WAITERS)
            .fetch_one(&h.pool)
            .await
            .unwrap();
        if waiting >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(waiting, 2, "both updates must wait for the held rows");
    sqlx::query("commit").execute(&mut holder).await.unwrap();
    let replies = tasks.join_all().await;
    let saved = replies
        .iter()
        .filter(|reply| reply.status == StatusCode::OK)
        .count();
    let refused: Vec<&Reply> = replies
        .iter()
        .filter(|reply| reply.status == StatusCode::CONFLICT)
        .collect();
    assert_eq!(
        (saved, refused.len()),
        (1, 1),
        "{:?}",
        replies.iter().map(Reply::summary).collect::<Vec<_>>()
    );
    assert_problem(refused[0], StatusCode::CONFLICT, "last_auth_method");
    let still_enabled: i64 =
        sqlx::query_scalar("select count(*) from auth_method where org_id = $1 and enabled")
            .bind(h.scope.org_id())
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert_eq!(still_enabled, 1);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn password_settings_are_written_only_with_the_current_etag() {
    let h = Harness::new(4).await;
    let console = setup(&h, true).await;
    let settings = json!({"min_length": 20, "lockout_after": 5, "lockout_minutes": 30});
    let path = format!("{METHODS_PATH}/local");
    let body = json!({ "settings": settings, "label": "Staff account" });
    let missing = call(&h, &console, Method::PATCH, &path, None, body.clone()).await;
    assert_problem(
        &missing,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let stale = call(
        &h,
        &console,
        Method::PATCH,
        &path,
        Some("\"method-local-0\""),
        body.clone(),
    )
    .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );

    let saved = patch(&h, &console, "local", body).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());
    assert_eq!(saved.body["settings"], settings);
    assert_eq!(saved.body["label"], "Staff account");
    let config: Value = sqlx::query_scalar("select config from auth_method where id = 'local'")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(config["min_length"], 20);

    let short = patch(
        &h,
        &console,
        "local",
        json!({"settings": {"min_length": 7, "lockout_after": 5, "lockout_minutes": 30}}),
    )
    .await;
    assert_problem(
        &short,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(
        short.body["errors"],
        json!([{"field": "settings.min_length", "code": "out_of_range"}])
    );
    let foreign = patch(&h, &console, "corp", json!({ "settings": settings })).await;
    assert_problem(
        &foreign,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    let unknown = call(
        &h,
        &console,
        Method::PATCH,
        &format!("{METHODS_PATH}/nobody"),
        Some("*"),
        json!({"enabled": true}),
    )
    .await;
    assert_problem(&unknown, StatusCode::NOT_FOUND, "not_found");

    let audit: Vec<Value> = sqlx::query_scalar(
        "select details from audit_event where action = 'method.updated' order by at, id",
    )
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert_eq!(audit.len(), 1);
    let fields: Vec<&str> = audit[0]["diff"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        ["label", "min_length", "lockout_after", "lockout_minutes"]
    );
    assert!(!h.audit_text().await.contains(SECRET));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_order_must_name_every_method_once() {
    let h = Harness::new(4).await;
    let console = setup(&h, true).await;
    for ids in [
        json!(["local"]),
        json!(["local", "local"]),
        json!(["local", "corp", "x"]),
    ] {
        let reply = call(
            &h,
            &console,
            Method::PUT,
            ORDER_PATH,
            None,
            json!({ "method_ids": ids }),
        )
        .await;
        assert_problem(
            &reply,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        );
    }
    let reordered = call(
        &h,
        &console,
        Method::PUT,
        ORDER_PATH,
        None,
        json!({"method_ids": ["corp", "local"]}),
    )
    .await;
    assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.summary());
    let positions: Vec<(String, i64)> = reordered.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["id"].as_str().unwrap().to_owned(),
                item["position"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(positions, [("corp".to_owned(), 1), ("local".to_owned(), 2)]);
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from audit_event where action = 'auth_method_order.updated'",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    h.finish().await;
}
