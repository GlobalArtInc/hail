mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, admin_user, etag};
use axum::http::{Method, StatusCode};
use hail_server::store::admin_roles::{self, AdminRole};
use serde_json::json;
use signin_support::PASSWORD;
use uuid::Uuid;

async fn line(crud: &Crud, account: Uuid, server: Uuid, user: Uuid, at: i32) -> Uuid {
    sqlx::query(
        "insert into sip_account (id, org_id, sip_server_id, aor, display_name) \
         values ($1, $2, $3, $4, 'Line')",
    )
    .bind(account)
    .bind(crud.h.scope.org_id())
    .bind(server)
    .bind(format!("sip:{at}@pbx.own.test"))
    .execute(&crud.h.pool)
    .await
    .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into assignment (id, org_id, account_id, user_id, position) \
         values ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(crud.h.scope.org_id())
    .bind(account)
    .bind(user)
    .bind(at)
    .execute(&crud.h.pool)
    .await
    .unwrap();
    id
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reorder_a_role_grant_and_an_assignment_insert_never_wait_in_a_cycle() {
    let crud = Crud::new().await;
    let bea = admin_user(&crud.h, "bea@own.test").await;
    assert!(crud.admin < bea);
    let carl = crud.h.user("carl@own.test", Some(PASSWORD), false).await;
    let server = Uuid::now_v7();
    sqlx::query(
        "insert into sip_server (id, org_id, label, domain) values ($1, $2, 'Main', 'pbx.own.test')",
    )
    .bind(server)
    .bind(crud.h.scope.org_id())
    .execute(&crud.h.pool)
    .await
    .unwrap();
    let mut accounts = [Uuid::now_v7(), Uuid::now_v7()];
    accounts.sort();
    let [s0, s1] = accounts;
    let first = line(&crud, s0, server, bea, 1).await;
    let second = line(&crud, s1, server, bea, 2).await;
    let tag = etag(&crud.get(&format!("/users/{bea}")).await);
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from sip_account where id = $1 for update")
        .bind(s0)
        .execute(&mut *holder)
        .await
        .unwrap();
    let order = format!("/users/{bea}/account-order");
    let body = json!({ "assignment_ids": [second.to_string(), first.to_string()] });
    let matching = [("if-match", tag.as_str())];
    let reorder = crud.call(Method::PUT, &order, Some(body), &matching);
    let grant_path = format!("/users/{carl}/roles/admin");
    let grant = async {
        crud.wait_for_lock_waiters(1).await;
        crud.call(Method::PUT, &grant_path, None, &[]).await
    };
    let (inserted, finished) = tokio::sync::oneshot::channel::<()>();
    let insert = async {
        crud.wait_for_lock_waiters(2).await;
        let mut tx = crud.h.pool.begin().await.unwrap();
        sqlx::query("select id from sip_account where id = $1 for update")
            .bind(s1)
            .execute(&mut *tx)
            .await
            .unwrap();
        let done = sqlx::query(
            "insert into assignment (id, org_id, account_id, user_id, position) \
             values ($1, $2, $3, $4, 9)",
        )
        .bind(Uuid::now_v7())
        .bind(crud.h.scope.org_id())
        .bind(s1)
        .bind(crud.admin)
        .execute(&mut *tx)
        .await;
        let done = match done {
            Ok(_) => tx.commit().await.map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let _ = inserted.send(());
        done
    };
    let release = async {
        crud.wait_for_lock_waiters(2).await;
        tokio::select! {
            _ = finished => {}
            () = crud.wait_for_lock_waiters(3) => {}
        }
        holder.commit().await.unwrap();
    };
    let (reordered, granted, done, ()) = tokio::join!(reorder, grant, insert, release);
    assert_eq!(done, Ok(()));
    assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.summary());
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.summary());
    crud.finish().await;
}

async fn race_a_first_password(method: Method, action: &str) {
    let crud = Crud::new().await;
    let bea = crud.h.user("bea@own.test", None, false).await;
    admin_roles::grant(&crud.h.pool, &crud.h.scope, bea, AdminRole::Admin)
        .await
        .unwrap();
    let cyd = admin_user(&crud.h, "cyd@own.test").await;
    assert!(crud.admin < bea && bea < cyd);
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where id = $1 for no key update")
        .bind(cyd)
        .execute(&mut *holder)
        .await
        .unwrap();
    let change_path = format!("/users/{bea}/{action}");
    let change = crud.call(method, &change_path, None, &[]);
    let reset_path = format!("/users/{bea}/reset-password");
    let body =
        json!({"password": {"mode": "generate"}, "must_change": true, "sign_out_devices": false});
    let reset = async {
        crud.wait_for_lock_waiters(1).await;
        crud.post(&reset_path, Some(body)).await
    };
    let release = async {
        crud.wait_for_lock_waiters(2).await;
        holder.commit().await.unwrap();
    };
    let (changed, reset, ()) = tokio::join!(change, reset, release);
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.summary());
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.summary());
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_role_removal_and_a_first_password_for_the_same_administrator_never_wait_in_a_cycle() {
    race_a_first_password(Method::DELETE, "roles/admin").await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_disable_and_a_first_password_for_the_same_administrator_never_wait_in_a_cycle() {
    race_a_first_password(Method::POST, "disable").await;
}
