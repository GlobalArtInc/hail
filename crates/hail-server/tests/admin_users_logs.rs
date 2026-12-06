mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use admin_crud_support::{Crud, assert_no_store, assert_problem};
use axum::http::{Method, StatusCode};
use hail_proto::Secret;
use hail_server::passwords;
use serde_json::{Value, json};
use uuid::Uuid;

const KEY: &str = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d";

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
async fn a_generated_password_is_shown_once_and_never_stored_logged_or_replayed_on_any_thread() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let crud = Crud::new().await;
    let key = [("idempotency-key", KEY)];
    let body = json!({
        "email": "bob@own.test",
        "display_name": "Bob Builder",
        "attributes": {"extension": "1001"},
        "group_ids": [],
        "password": {"mode": "generate"},
    });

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
