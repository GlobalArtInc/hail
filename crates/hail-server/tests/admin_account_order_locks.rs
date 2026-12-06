mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, etag};
use axum::http::{Method, StatusCode};
use hail_server::store::groups::{self, GroupSource};
use serde_json::json;
use signin_support::PASSWORD;
use uuid::Uuid;

async fn group_line(crud: &Crud, id: Uuid, server: Uuid, group: Uuid, at: i32) {
    let account = Uuid::now_v7();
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
    sqlx::query(
        "insert into assignment (id, org_id, account_id, group_id, position) \
         values ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(crud.h.scope.org_id())
    .bind(account)
    .bind(group)
    .bind(at)
    .execute(&crud.h.pool)
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reorder_and_a_group_deletion_over_the_same_lines_both_finish() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let server = Uuid::now_v7();
    sqlx::query(
        "insert into sip_server (id, org_id, label, domain) values ($1, $2, 'Main', 'pbx.own.test')",
    )
    .bind(server)
    .bind(crud.h.scope.org_id())
    .execute(&crud.h.pool)
    .await
    .unwrap();
    let sales = groups::create(&crud.h.pool, &crud.h.scope, "Sales", GroupSource::Local)
        .await
        .unwrap()
        .id;
    groups::add_member(&crud.h.pool, &crud.h.scope, sales, bob)
        .await
        .unwrap();
    let mut ids = [Uuid::now_v7(), Uuid::now_v7()];
    ids.sort();
    let [lo, hi] = ids;
    group_line(&crud, hi, server, sales, 1).await;
    group_line(&crud, lo, server, sales, 2).await;
    let user_tag = etag(&crud.get(&format!("/users/{bob}")).await);
    let group_tag = etag(&crud.get(&format!("/groups/{sales}")).await);

    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from assignment where id = $1 for update")
        .bind(lo)
        .execute(&mut *holder)
        .await
        .unwrap();
    let order = format!("/users/{bob}/account-order");
    let body = json!({ "assignment_ids": [lo.to_string(), hi.to_string()] });
    let matching = [("if-match", user_tag.as_str())];
    let reorder = crud.call(Method::PUT, &order, Some(body), &matching);
    let group = format!("/groups/{sales}");
    let deletion = async {
        crud.wait_for_lock_waiters(1).await;
        crud.call(
            Method::DELETE,
            &group,
            None,
            &[("if-match", group_tag.as_str())],
        )
        .await
    };
    let release = async {
        crud.wait_for_lock_waiters(2).await;
        holder.commit().await.unwrap();
    };
    let (reordered, deleted, ()) = tokio::join!(reorder, deletion, release);
    assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.summary());
    assert_eq!(
        deleted.status,
        StatusCode::NO_CONTENT,
        "{}",
        deleted.summary()
    );
    assert_eq!(crud.audit_count("account_order.updated").await, 1);
    assert_eq!(crud.audit_count("group.deleted").await, 1);
    let left = crud.get(&format!("/users/{bob}")).await;
    assert_eq!(left.body["accounts"], json!([]), "{}", left.summary());
    crud.finish().await;
}
