mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, admin_user, assert_no_store, assert_problem, sign_in};
use axum::http::{Method, StatusCode};
use hail_proto::Secret;
use hail_server::passwords;
use serde_json::{Value, json};
use signin_support::{PASSWORD, fail};
use uuid::Uuid;

async fn scalar(crud: &Crud, sql: &'static str, id: Uuid) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap()
}

async fn live_sessions(crud: &Crud, id: Uuid) -> i64 {
    scalar(
        crud,
        "select count(*) from session where user_id = $1 and revoked_at is null",
        id,
    )
    .await
}

async fn active_devices(crud: &Crud, id: Uuid) -> i64 {
    scalar(
        crud,
        "select count(*) from device where user_id = $1 and status = 'active'",
        id,
    )
    .await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_administrator_cannot_disable_themselves_or_the_last_active_administrator() {
    let crud = Crud::new().await;
    let own = format!("/users/{}/disable", crud.admin);
    let reply = crud.post(&own, None).await;
    assert_problem(&reply, StatusCode::CONFLICT, "cannot_disable_self");
    assert_eq!(live_sessions(&crud, crud.admin).await, 1);

    let bea = admin_user(&crud.h, "bea@own.test").await;
    let bea_console = sign_in(&crud.h, bea).await;
    let mut tx = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where id = any($1) order by id for update")
        .bind(vec![crud.admin, bea])
        .execute(&mut *tx)
        .await
        .unwrap();
    let path = format!("/users/{}/disable", crud.admin);
    let racing = {
        let console = bea_console;
        let crud = &crud;
        async move { crud.call_as(&console, Method::POST, &path, None, &[]).await }
    };
    let release = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        sqlx::query("update app_user set status = 'disabled' where id = $1")
            .bind(bea)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    let (reply, ()) = tokio::join!(racing, release);
    assert_problem(&reply, StatusCode::CONFLICT, "last_admin");
    let status: String = sqlx::query_scalar("select status from app_user where id = $1")
        .bind(crud.admin)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert_eq!(status, "active");
    crud.finish().await;
}

async fn wait_for_a_lock_waiter(crud: &Crud) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the request never waited for the administrator rows");
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_administrator_disabled_while_waiting_cannot_finish_a_disable() {
    let crud = Crud::new().await;
    let bea = admin_user(&crud.h, "bea@own.test").await;
    let cid = admin_user(&crud.h, "cid@own.test").await;
    let bea_console = sign_in(&crud.h, bea).await;
    sign_in(&crud.h, cid).await;
    let mut tx = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where id = any($1) order by id for update")
        .bind(vec![crud.admin, bea, cid])
        .execute(&mut *tx)
        .await
        .unwrap();
    let path = format!("/users/{cid}/disable");
    let racing = {
        let console = bea_console;
        let crud = &crud;
        async move { crud.call_as(&console, Method::POST, &path, None, &[]).await }
    };
    let release = async {
        wait_for_a_lock_waiter(&crud).await;
        sqlx::query("update app_user set status = 'disabled' where id = $1")
            .bind(bea)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    let (reply, ()) = tokio::join!(racing, release);
    assert_problem(&reply, StatusCode::FORBIDDEN, "forbidden");
    let status: String = sqlx::query_scalar("select status from app_user where id = $1")
        .bind(cid)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert_eq!(status, "active");
    assert_eq!(live_sessions(&crud, cid).await, 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disable_signs_the_user_out_everywhere_and_enable_restores_nothing() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let app = crud.h.sign_in("bob@own.test", PASSWORD).await;
    let bob_admin = admin_user(&crud.h, "bea@own.test").await;
    let console = sign_in(&crud.h, bob_admin).await;
    assert_eq!(active_devices(&crud, bob).await, 1);

    let disabled = crud.post(&format!("/users/{bob}/disable"), None).await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.summary());
    assert_eq!(disabled.body["status"], "disabled");
    assert_eq!(disabled.body["device_count"], 0);
    assert_eq!(live_sessions(&crud, bob).await, 0);
    assert_eq!(active_devices(&crud, bob).await, 0);
    let refreshed = crud.h.refresh(&app.refresh).await;
    assert_eq!(
        refreshed.status,
        StatusCode::BAD_REQUEST,
        "{}",
        refreshed.summary()
    );

    let again = crud.post(&format!("/users/{bob}/disable"), None).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(crud.audit_count("user.disabled").await, 1);

    let other_admin = crud
        .post(&format!("/users/{bob_admin}/disable"), None)
        .await;
    assert_eq!(
        other_admin.status,
        StatusCode::OK,
        "{}",
        other_admin.summary()
    );
    let refused = crud
        .call_as(&console, Method::GET, "/session", None, &[])
        .await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);

    let enabled = crud.post(&format!("/users/{bob}/enable"), None).await;
    assert_eq!(enabled.status, StatusCode::OK, "{}", enabled.summary());
    assert_eq!(enabled.body["status"], "active");
    assert_eq!(active_devices(&crud, bob).await, 0);
    let device = app.device_id.unwrap();
    let revoked: String = sqlx::query_scalar("select status from device where id = $1::uuid")
        .bind(&device)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert_eq!(revoked, "revoked");
    assert_eq!(crud.audit_count("user.enabled").await, 1);
    assert_problem(
        &crud
            .post(&format!("/users/{}/enable", Uuid::now_v7()), None)
            .await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unlock_clears_the_name_counter_and_keeps_the_password() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    fail(&crud.h, "bob@own.test", 5, "198.51.100.7:4000").await;
    let failures = || async {
        sqlx::query_scalar::<_, i64>("select count(*) from signin_failure")
            .fetch_one(&crud.h.pool)
            .await
            .unwrap()
    };
    let before = failures().await;
    assert_eq!(before, 2);
    let shown = crud.get(&format!("/users/{bob}")).await;
    assert_eq!(shown.body["failed_attempts"], 5, "{}", shown.summary());

    let key = crud.h.signin.failure_key(&crud.h.scope).await.unwrap();
    let name = key.name(&crud.h.scope, "bob@own.test");
    sqlx::query(
        "update signin_failure set locked_until = now() + interval '10 minutes' \
         where username_hash = $1",
    )
    .bind(name.as_slice())
    .execute(&crud.h.pool)
    .await
    .unwrap();
    let locked = crud.get("/users?status=locked").await;
    assert_eq!(locked.body["total"], 1, "{}", locked.summary());
    assert_eq!(locked.body["items"][0]["email"], "bob@own.test");
    assert!(locked.body["items"][0]["locked_until"].is_string());
    assert_eq!(crud.get("/users?status=active").await.body["total"], 1);

    let unlocked = crud.post(&format!("/users/{bob}/unlock"), None).await;
    assert_eq!(unlocked.status, StatusCode::OK, "{}", unlocked.summary());
    assert_eq!(unlocked.body["failed_attempts"], 0);
    assert_eq!(unlocked.body["locked_until"], Value::Null);
    assert_eq!(failures().await, before - 1);
    assert_eq!(crud.get("/users?status=locked").await.body["total"], 0);
    assert_eq!(crud.audit_count("user.unlocked").await, 1);
    let again = crud.post(&format!("/users/{bob}/unlock"), None).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(crud.audit_count("user.unlocked").await, 1);
    assert!(
        passwords::verify(
            &crud.h.pool,
            &crud.h.scope,
            crud.h.signin.hasher(),
            bob,
            &Secret::new(PASSWORD)
        )
        .await
        .unwrap()
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reset_ends_sessions_only_when_asked_and_never_revokes_devices() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let peer = "198.51.100.7:4000";
    let started = crud.h.start_from(peer).await;
    let signed_in = crud
        .h
        .credentials_from(&started.session, "bob@own.test", PASSWORD, peer)
        .await;
    let exchanged = crud
        .h
        .exchange(&signin_support::code_of(&signed_in), &started.verifier)
        .await;
    assert_eq!(exchanged.status, StatusCode::OK, "{}", exchanged.summary());
    fail(&crud.h, "bob@own.test", 3, "203.0.113.9:4000").await;
    let known = "select count(*) from known_network where user_id = $1";
    assert_eq!(scalar(&crud, known, bob).await, 1);
    let path = format!("/users/{bob}/reset-password");

    let kept = crud
        .post(
            &path,
            Some(json!({"password": {"mode": "set", "value": "another good secret"}, "must_change": false, "sign_out_devices": false})),
        )
        .await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.summary());
    assert_eq!(kept.body["one_time_password"], Value::Null);
    assert_eq!(live_sessions(&crud, bob).await, 1);
    assert_eq!(kept.body["user"]["failed_attempts"], 0);
    assert_eq!(scalar(&crud, known, bob).await, 0);

    let reply = crud
        .post(
            &path,
            Some(json!({"password": {"mode": "generate"}, "must_change": true, "sign_out_devices": true})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_no_store(&reply);
    let password = reply.body["one_time_password"].as_str().unwrap().to_owned();
    assert_eq!(reply.body["user"]["must_change_password"], true);
    assert_eq!(live_sessions(&crud, bob).await, 0);
    assert_eq!(active_devices(&crud, bob).await, 1);
    assert!(
        passwords::verify(
            &crud.h.pool,
            &crud.h.scope,
            crud.h.signin.hasher(),
            bob,
            &Secret::new(password.clone())
        )
        .await
        .unwrap()
    );
    let audit = crud.audit_text().await;
    assert!(!audit.contains(&password), "{audit}");
    assert!(!audit.contains("another good secret"), "{audit}");
    assert_eq!(crud.audit_count("password_reset").await, 2);
    assert!(
        audit.contains(&format!("user:{} password_reset", crud.admin)),
        "{audit}"
    );

    let short = crud
        .post(
            &path,
            Some(json!({"password": {"mode": "set", "value": "tiny-pw1"}, "must_change": true, "sign_out_devices": true})),
        )
        .await;
    assert_problem(
        &short,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert!(!short.raw().contains("tiny-pw1"));
    assert_problem(
        &crud
            .post(
                &format!("/users/{}/reset-password", Uuid::now_v7()),
                Some(json!({"password": {"mode": "generate"}, "must_change": true, "sign_out_devices": true})),
            )
            .await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    crud.finish().await;
}
