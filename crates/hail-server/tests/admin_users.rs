mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use admin_crud_support::{Crud, assert_no_store, assert_problem, etag};
use axum::http::{Method, StatusCode};
use hail_proto::Secret;
use hail_server::passwords;
use serde_json::{Value, json};
use uuid::Uuid;

const KEY: &str = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d";

fn new_user(email: &str) -> Value {
    json!({
        "email": email,
        "display_name": "Bob Builder",
        "attributes": {"extension": "1001"},
        "group_ids": [],
        "password": {"mode": "generate"},
    })
}

async fn users_with(crud: &Crud, email: &str) -> i64 {
    sqlx::query_scalar("select count(*) from app_user where email = $1")
        .bind(email)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap()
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
async fn a_generated_password_is_shown_once_and_never_stored_logged_or_replayed() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let crud = Crud::new().await;
    let key = [("idempotency-key", KEY)];
    let body = new_user("bob@own.test");

    let first = crud
        .call(Method::POST, "/users", Some(body.clone()), &key)
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.summary());
    assert_no_store(&first);
    let password = first.body["one_time_password"].as_str().unwrap().to_owned();
    assert!(password.len() >= 22, "{}", password.len());
    assert_eq!(first.body["password_unavailable"], false);
    assert_eq!(first.body["user"]["must_change_password"], true);
    assert_eq!(first.body["user"]["attributes"]["extension"], "1001");
    let id = Uuid::parse_str(first.body["user"]["id"].as_str().unwrap()).unwrap();
    assert!(
        passwords::verify(
            &crud.h.pool,
            &crud.h.scope,
            crud.h.signin.hasher(),
            id,
            &Secret::new(password.clone())
        )
        .await
        .unwrap()
    );

    let replay = crud
        .call(Method::POST, "/users", Some(body.clone()), &key)
        .await;
    assert_eq!(replay.status, StatusCode::CREATED, "{}", replay.summary());
    assert_eq!(replay.headers["idempotency-replayed"], "true");
    assert_eq!(replay.body["one_time_password"], Value::Null);
    assert_eq!(replay.body["password_unavailable"], true);
    assert_eq!(replay.body["user"]["id"], first.body["user"]["id"]);
    assert_eq!(users_with(&crud, "bob@own.test").await, 1);

    let mut other = body.clone();
    other["display_name"] = json!("Robert");
    let conflict = crud.call(Method::POST, "/users", Some(other), &key).await;
    assert_problem(&conflict, StatusCode::CONFLICT, "idempotency_conflict");

    let stored: String = sqlx::query_scalar("select response::text from idempotency_record")
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert!(!stored.contains(&password));
    assert_eq!(crud.audit_count("user.created").await, 1);
    let audit = crud.audit_text().await;
    assert!(!audit.contains(&password), "{audit}");
    assert!(audit.contains("\"request_id\""), "{audit}");
    crud.finish().await;
    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(!logs.contains(&password));
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_retries_with_one_key_create_one_user() {
    let crud = Arc::new(Crud::new().await);
    let session: Uuid = sqlx::query_scalar(
        "select id from session where console_secret_hash is not null and revoked_at is null",
    )
    .fetch_one(&crud.h.pool)
    .await
    .unwrap();
    let mut blocker = crud.h.pool.begin().await.unwrap();
    sqlx::query(
        "insert into idempotency_record (org_id, session_id, route, key, fingerprint, created_at) \
         values ($1, $2, 'POST /users', $3, decode(repeat('00', 32), 'hex'), now())",
    )
    .bind(crud.h.scope.org_id())
    .bind(session)
    .bind(Uuid::parse_str(KEY).unwrap())
    .execute(&mut *blocker)
    .await
    .unwrap();
    let mut tasks = Vec::new();
    for _ in 0..3 {
        let crud = crud.clone();
        tasks.push(tokio::spawn(async move {
            crud.call(
                Method::POST,
                "/users",
                Some(new_user("race@own.test")),
                &[("idempotency-key", KEY)],
            )
            .await
        }));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
        if waiting >= 3 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the requests never met at the key"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    blocker.rollback().await.unwrap();
    let mut passwords = 0;
    for task in tasks {
        let reply = task.await.unwrap();
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
        if reply.body["one_time_password"].is_string() {
            passwords += 1;
        }
    }
    assert_eq!(passwords, 1);
    assert_eq!(users_with(&crud, "race@own.test").await, 1);
    Arc::try_unwrap(crud).ok().unwrap().finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn creation_is_validated_and_set_passwords_follow_the_policy() {
    let crud = Crud::new().await;
    let mut short = new_user("carol@own.test");
    short["password"] = json!({"mode": "set", "value": "elevenchars"});
    let reply = crud.post("/users", Some(short)).await;
    assert_problem(
        &reply,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(reply.body["errors"][0]["field"], "password.value");
    assert_eq!(reply.body["errors"][0]["code"], "too_short");
    assert!(!reply.raw().contains("elevenchars"));

    let mut unknown = new_user("carol@own.test");
    unknown["role"] = json!("admin");
    let reply = crud.post("/users", Some(unknown)).await;
    assert_problem(
        &reply,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(
        reply.body["errors"][0],
        json!({"field": "role", "code": "unknown"})
    );

    let mut group = new_user("carol@own.test");
    group["group_ids"] = json!([Uuid::now_v7().to_string()]);
    let reply = crud.post("/users", Some(group)).await;
    assert_problem(
        &reply,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(reply.body["errors"][0]["field"], "group_ids.0");

    let taken = crud.post("/users", Some(new_user("ADA@own.test"))).await;
    assert_problem(&taken, StatusCode::CONFLICT, "email_taken");
    assert_eq!(users_with(&crud, "carol@own.test").await, 0);

    let mut set = new_user("carol@own.test");
    set["password"] = json!({"mode": "set", "value": "a long enough secret"});
    let reply = crud.post("/users", Some(set)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    assert_eq!(reply.body["one_time_password"], Value::Null);
    assert_eq!(reply.body["user"]["must_change_password"], true);
    assert!(!crud.audit_text().await.contains("a long enough secret"));
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn edits_need_the_current_etag() {
    let crud = Crud::new().await;
    let created = crud.post("/users", Some(new_user("bob@own.test"))).await;
    let id = created.body["user"]["id"].as_str().unwrap().to_owned();
    let path = format!("/users/{id}");
    let shown = crud.get(&path).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.summary());
    let current = etag(&shown);
    let change = json!({"display_name": "Robert", "must_change_password": false});

    let missing = crud
        .call(Method::PATCH, &path, Some(change.clone()), &[])
        .await;
    assert_problem(
        &missing,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let stale = crud
        .call(
            Method::PATCH,
            &path,
            Some(change.clone()),
            &[("if-match", "\"user-0-1\"")],
        )
        .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    assert_eq!(crud.get(&path).await.body["display_name"], "Bob Builder");

    let updated = crud
        .call(
            Method::PATCH,
            &path,
            Some(change.clone()),
            &[("if-match", &current)],
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.summary());
    assert_eq!(updated.body["display_name"], "Robert");
    assert_eq!(updated.body["must_change_password"], false);
    assert_ne!(etag(&updated), current);
    let again = crud
        .call(
            Method::PATCH,
            &path,
            Some(change),
            &[("if-match", &current)],
        )
        .await;
    assert_problem(
        &again,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );

    let must_change: bool =
        sqlx::query_scalar("select must_change from user_password where user_id = $1")
            .bind(Uuid::parse_str(&id).unwrap())
            .fetch_one(&crud.h.pool)
            .await
            .unwrap();
    assert!(!must_change);
    let taken = crud
        .call(
            Method::PATCH,
            &path,
            Some(json!({"email": "ada@own.test"})),
            &[("if-match", &etag(&updated))],
        )
        .await;
    assert_problem(&taken, StatusCode::CONFLICT, "email_taken");
    let audit = crud.audit_text().await;
    assert!(audit.contains("user.updated"), "{audit}");
    assert!(audit.contains("\"before\": \"Bob Builder\""), "{audit}");
    assert_problem(
        &crud.get(&format!("/users/{}", Uuid::now_v7())).await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_list_pages_by_name_with_filters_and_a_stable_cursor() {
    let crud = Crud::new().await;
    for (email, name) in [
        ("c@own.test", "Carol"),
        ("b@own.test", "bob"),
        ("d@own.test", "Dave"),
    ] {
        let mut body = new_user(email);
        body["display_name"] = json!(name);
        assert_eq!(
            crud.post("/users", Some(body)).await.status,
            StatusCode::CREATED
        );
    }
    let first = crud.get("/users?limit=2").await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.summary());
    assert_eq!(first.body["total"], 4);
    let names: Vec<&str> = first.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ada@own.test", "bob"]);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let second = crud.get(&format!("/users?limit=2&cursor={cursor}")).await;
    let names: Vec<&str> = second.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Carol", "Dave"]);
    assert_eq!(second.body["next_cursor"], Value::Null);

    let found = crud.get("/users?q=AVE").await;
    assert_eq!(found.body["total"], 1);
    assert_eq!(found.body["items"][0]["email"], "d@own.test");
    for bad in [
        "/users?cursor=nonsense",
        "/users?limit=500",
        "/users?status=gone",
        "/users?sort=name",
    ] {
        assert_problem(
            &crud.get(bad).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        );
    }
    assert_eq!(crud.get("/users?status=disabled").await.body["total"], 0);
    assert_eq!(crud.get("/users?status=active&q=").await.body["total"], 4);
    crud.finish().await;
}
