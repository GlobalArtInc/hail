mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Console, Crud, admin_user, assert_problem, etag, sign_in};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use signin_support::PASSWORD;
use tokens_support::Reply;
use uuid::Uuid;

const GRANTED: &str = "user.role_granted";
const REVOKED: &str = "user.role_revoked";

fn role(user: Uuid) -> String {
    format!("/users/{user}/roles/admin")
}

async fn count(crud: &Crud, sql: &'static str, id: Uuid) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap()
}

async fn console_sessions(crud: &Crud, id: Uuid) -> i64 {
    let sql = "select count(*) from session where user_id = $1 \
               and client_id = 'hail-console' and revoked_at is null";
    count(crud, sql, id).await
}

async fn live_sessions(crud: &Crud, id: Uuid) -> i64 {
    let sql = "select count(*) from session where user_id = $1 and revoked_at is null";
    count(crud, sql, id).await
}

async fn live_families(crud: &Crud, id: Uuid) -> i64 {
    let sql = "select count(*) from refresh_family f join session s on s.id = f.session_id \
               where s.user_id = $1 and f.revoked_at is null";
    count(crud, sql, id).await
}

async fn give_console_families(crud: &Crud, id: Uuid) {
    sqlx::query(
        "insert into refresh_family (id, org_id, session_id) \
         select gen_random_uuid(), org_id, id from session \
         where user_id = $1 and client_id = 'hail-console' and revoked_at is null",
    )
    .bind(id)
    .execute(&crud.h.pool)
    .await
    .unwrap();
}

async fn active_admins(crud: &Crud) -> Vec<Uuid> {
    sqlx::query_scalar(
        "select u.id from app_user u join admin_role r on r.user_id = u.id \
         where r.role = 'admin' and u.status = 'active' order by u.id",
    )
    .fetch_all(&crud.h.pool)
    .await
    .unwrap()
}

async fn hold_admins(crud: &Crud, ids: Vec<Uuid>) -> sqlx::Transaction<'static, sqlx::Postgres> {
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where id = any($1) order by id for update")
        .bind(ids)
        .execute(&mut *holder)
        .await
        .unwrap();
    holder
}

async fn session(crud: &Crud, console: &Console) -> StatusCode {
    crud.call_as(console, Method::GET, "/session", None, &[])
        .await
        .status
}

fn one_through(a: &Reply, b: &Reply) {
    let (passed, refused) = if a.status == StatusCode::OK {
        (a, b)
    } else {
        (b, a)
    };
    assert_eq!(passed.status, StatusCode::OK, "{}", passed.summary());
    assert_problem(refused, StatusCode::CONFLICT, "last_admin");
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_admin_role_is_granted_and_removed_through_its_own_routes() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let app = crud.h.sign_in("bob@own.test", PASSWORD).await;
    let before = crud.get(&format!("/users/{bob}")).await;
    assert_eq!(before.body["roles"], json!([]), "{}", before.summary());
    let plain = etag(&before);

    let granted = crud.call(Method::PUT, &role(bob), None, &[]).await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.summary());
    assert_eq!(granted.body["roles"], json!(["admin"]));
    let promoted = etag(&granted);
    assert_ne!(promoted, plain);
    let again = crud.call(Method::PUT, &role(bob), None, &[]).await;
    assert_eq!(etag(&again), promoted);
    assert_eq!(crud.audit_count(GRANTED).await, 1);
    let listed = crud.get("/users").await;
    let row = listed.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == bob.to_string())
        .unwrap()
        .clone();
    assert_eq!(row["roles"], json!(["admin"]));

    let console = sign_in(&crud.h, bob).await;
    sign_in(&crud.h, bob).await;
    assert_eq!(console_sessions(&crud, bob).await, 2);
    give_console_families(&crud, bob).await;
    assert_eq!(live_families(&crud, bob).await, 3);
    assert_eq!(session(&crud, &console).await, StatusCode::OK);

    let removed = crud.call(Method::DELETE, &role(bob), None, &[]).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.summary());
    assert_eq!(removed.body["roles"], json!([]));
    let demoted = etag(&removed);
    assert_ne!(demoted, promoted);
    assert_eq!(console_sessions(&crud, bob).await, 0);
    assert_eq!(live_sessions(&crud, bob).await, 1);
    assert_eq!(live_families(&crud, bob).await, 1);
    assert_eq!(session(&crud, &console).await, StatusCode::UNAUTHORIZED);
    let ended = "select count(*) from event where user_id = $1 and kind = 'session_revoked'";
    assert_eq!(count(&crud, ended, bob).await, 2);
    let refreshed = crud.h.refresh(&app.refresh).await;
    assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.summary());

    let again = crud.call(Method::DELETE, &role(bob), None, &[]).await;
    assert_eq!(etag(&again), demoted);
    assert_eq!(crud.audit_count(REVOKED).await, 1);
    let details: Value = sqlx::query_scalar("select details from audit_event where action = $1")
        .bind(REVOKED)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert_eq!(
        details["diff"],
        json!([{"field": "roles", "before": ["admin"], "after": []}])
    );
    assert_eq!(
        details["params"],
        json!({"user": "bob@own.test", "role": "admin"})
    );
    assert_eq!(details["ended_console_sessions"], 2);
    let audit = crud.audit_text().await;
    for secret in [&console.csrf, &console.cookie, &crud.console.csrf] {
        assert!(!audit.contains(secret.as_str()), "{audit}");
    }

    let own = crud
        .call(Method::DELETE, &role(crud.admin), None, &[])
        .await;
    assert_problem(&own, StatusCode::CONFLICT, "cannot_revoke_self");
    assert_eq!(active_admins(&crud).await, [crud.admin]);
    assert_eq!(crud.get("/session").await.status, StatusCode::OK);
    for method in [Method::PUT, Method::DELETE] {
        let unknown = crud.call(method, &role(Uuid::now_v7()), None, &[]).await;
        assert_problem(&unknown, StatusCode::NOT_FOUND, "not_found");
    }
    assert_eq!(crud.audit_count(REVOKED).await, 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_administrators_removing_each_others_role_leave_one() {
    let crud = Crud::new().await;
    let bea = admin_user(&crud.h, "bea@own.test").await;
    let bea_console = sign_in(&crud.h, bea).await;
    let holder = hold_admins(&crud, vec![crud.admin, bea]).await;
    let release = async {
        crud.wait_for_lock_waiters(2).await;
        holder.commit().await.unwrap();
    };
    let (bea_role, ada_role) = (role(bea), role(crud.admin));
    let (a, b, ()) = tokio::join!(
        crud.call(Method::DELETE, &bea_role, None, &[]),
        crud.call_as(&bea_console, Method::DELETE, &ada_role, None, &[]),
        release
    );
    one_through(&a, &b);
    assert_eq!(active_admins(&crud).await.len(), 1);
    assert_eq!(crud.audit_count(REVOKED).await, 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_disable_and_a_role_removal_at_once_keep_an_active_administrator() {
    let crud = Crud::new().await;
    let bea = admin_user(&crud.h, "bea@own.test").await;
    let bea_console = sign_in(&crud.h, bea).await;
    let holder = hold_admins(&crud, vec![crud.admin, bea]).await;
    let release = async {
        crud.wait_for_lock_waiters(2).await;
        holder.commit().await.unwrap();
    };
    let disable = format!("/users/{}/disable", crud.admin);
    let bea_role = role(bea);
    let (a, b, ()) = tokio::join!(
        crud.call(Method::DELETE, &bea_role, None, &[]),
        crud.call_as(&bea_console, Method::POST, &disable, None, &[]),
        release
    );
    one_through(&a, &b);
    assert_eq!(active_admins(&crud).await.len(), 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_administrator_disabled_while_waiting_cannot_change_a_role() {
    let crud = Crud::new().await;
    let bea = admin_user(&crud.h, "bea@own.test").await;
    let cid = admin_user(&crud.h, "cid@own.test").await;
    let bea_console = sign_in(&crud.h, bea).await;
    let mut holder = hold_admins(&crud, vec![crud.admin, bea, cid]).await;
    let release = async {
        crud.wait_for_lock_waiters(1).await;
        sqlx::query("update app_user set status = 'disabled' where id = $1")
            .bind(bea)
            .execute(&mut *holder)
            .await
            .unwrap();
        holder.commit().await.unwrap();
    };
    let cid_role = role(cid);
    let (reply, ()) = tokio::join!(
        crud.call_as(&bea_console, Method::DELETE, &cid_role, None, &[]),
        release
    );
    assert_problem(&reply, StatusCode::FORBIDDEN, "forbidden");
    assert_eq!(active_admins(&crud).await, [crud.admin, cid]);
    assert_eq!(crud.audit_count(REVOKED).await, 0);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reset_of_ones_own_password_keeps_the_asking_console_session() {
    let crud = Crud::new().await;
    let other = sign_in(&crud.h, crud.admin).await;
    let app = crud.h.sign_in("ada@own.test", PASSWORD).await;
    assert_eq!(live_sessions(&crud, crud.admin).await, 3);
    give_console_families(&crud, crud.admin).await;
    assert_eq!(live_families(&crud, crud.admin).await, 3);
    let reply = crud
        .post(
            &format!("/users/{}/reset-password", crud.admin),
            Some(json!({"password": {"mode": "generate"}, "must_change": true, "sign_out_devices": true})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    let password = reply.body["one_time_password"].as_str().unwrap().to_owned();
    assert_eq!(live_sessions(&crud, crud.admin).await, 1);
    assert_eq!(live_families(&crud, crud.admin).await, 1);
    assert_eq!(crud.get("/session").await.status, StatusCode::OK);
    assert_eq!(session(&crud, &other).await, StatusCode::UNAUTHORIZED);
    let refreshed = crud.h.refresh(&app.refresh).await;
    assert_eq!(refreshed.status, StatusCode::BAD_REQUEST);
    let details: Value =
        sqlx::query_scalar("select details from audit_event where action = 'password_reset'")
            .fetch_one(&crud.h.pool)
            .await
            .unwrap();
    assert_eq!(details["revoked_sessions"], 2);
    assert!(!crud.audit_text().await.contains(&password));
    crud.finish().await;
}
