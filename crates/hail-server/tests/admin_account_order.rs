mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, assert_problem, etag};
use axum::http::{Method, StatusCode};
use hail_server::store::groups::{self, GroupSource};
use serde_json::{Value, json};
use signin_support::PASSWORD;
use tokens_support::Reply;
use uuid::Uuid;

const ORDERS: &str = "account_order.updated";

struct Lines {
    bob: Uuid,
    sales: Uuid,
    accounts: Vec<Uuid>,
    first: Uuid,
    second: Uuid,
    hidden: Uuid,
    shared: Uuid,
}

async fn account(crud: &Crud, server: Uuid, user: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into sip_account (id, org_id, sip_server_id, aor, display_name) \
         values ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(crud.h.scope.org_id())
    .bind(server)
    .bind(format!("sip:{user}@pbx.own.test"))
    .bind(format!("Line {user}"))
    .execute(&crud.h.pool)
    .await
    .unwrap();
    id
}

async fn assign(
    crud: &Crud,
    account: Uuid,
    assignee: (Option<Uuid>, Option<Uuid>),
    at: i32,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into assignment (id, org_id, account_id, user_id, group_id, position) \
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(crud.h.scope.org_id())
    .bind(account)
    .bind(assignee.0)
    .bind(assignee.1)
    .bind(at)
    .execute(&crud.h.pool)
    .await
    .unwrap();
    id
}

async fn lines(crud: &Crud) -> Lines {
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
    let mut accounts = Vec::new();
    for user in ["1001", "1002", "1003", "1004"] {
        accounts.push(account(crud, server, user).await);
    }
    let sales = groups::create(&crud.h.pool, &crud.h.scope, "Sales", GroupSource::Local)
        .await
        .unwrap()
        .id;
    groups::add_member(&crud.h.pool, &crud.h.scope, sales, bob)
        .await
        .unwrap();
    Lines {
        bob,
        sales,
        first: assign(crud, accounts[0], (Some(bob), None), 1).await,
        second: assign(crud, accounts[1], (Some(bob), None), 2).await,
        hidden: assign(crud, accounts[0], (None, Some(sales)), 1).await,
        shared: assign(crud, accounts[2], (None, Some(sales)), 3).await,
        accounts,
    }
}

async fn put(crud: &Crud, user: Uuid, ids: &[Uuid], headers: &[(&str, &str)]) -> Reply {
    let ids: Vec<String> = ids.iter().map(Uuid::to_string).collect();
    let path = format!("/users/{user}/account-order");
    crud.call(
        Method::PUT,
        &path,
        Some(json!({ "assignment_ids": ids })),
        headers,
    )
    .await
}

fn shown(reply: &Reply) -> Vec<(String, i64)> {
    reply.body["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["assignment_id"].as_str().unwrap().to_owned(),
                entry["position"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn numbered(ids: &[Uuid]) -> Vec<(String, i64)> {
    ids.iter()
        .zip(1..)
        .map(|(id, position)| (id.to_string(), position))
        .collect()
}

async fn versions(crud: &Crud, accounts: &[Uuid]) -> Vec<i64> {
    let mut found = Vec::new();
    for account in accounts {
        found.push(
            sqlx::query_scalar("select version from sip_account where id = $1")
                .bind(account)
                .fetch_one(&crud.h.pool)
                .await
                .unwrap(),
        );
    }
    found
}

async fn wait_for_waiters(crud: &Crud, wanted: i64) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
        if waiting >= wanted {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("fewer than {wanted} requests waited for a row lock");
}

async fn lockable(crud: &Crud, sql: &'static str, id: Uuid) -> bool {
    let mut tx = crud.h.pool.begin().await.unwrap();
    let outcome = sqlx::query(sql).bind(id).execute(&mut *tx).await;
    tx.rollback().await.unwrap();
    match outcome {
        Ok(_) => true,
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03") => false,
        Err(error) => panic!("{error}"),
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_order_needs_the_user_etag_and_exactly_the_shown_lines() {
    let crud = Crud::new().await;
    let l = lines(&crud).await;
    let user = format!("/users/{}", l.bob);
    let read = crud.get(&user).await;
    let tag = etag(&read);
    assert_eq!(
        shown(&read),
        [
            (l.first.to_string(), 1),
            (l.second.to_string(), 2),
            (l.shared.to_string(), 3)
        ]
    );
    let reversed = [l.shared, l.second, l.first];
    let matching = [("if-match", tag.as_str())];

    let missing = put(&crud, l.bob, &reversed, &[]).await;
    assert_problem(
        &missing,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let stale = put(&crud, l.bob, &reversed, &[("if-match", "\"user-0-1\"")]).await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let unknown = put(&crud, Uuid::now_v7(), &reversed, &[("if-match", "*")]).await;
    assert_problem(&unknown, StatusCode::NOT_FOUND, "not_found");
    let repeated = put(&crud, l.bob, &[l.shared, l.shared, l.first], &matching).await;
    assert_problem(
        &repeated,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    assert_eq!(
        repeated.body["errors"],
        json!([{"field": "assignment_ids.1", "code": "invalid"}])
    );
    let mismatch = json!([{"field": "assignment_ids", "code": "invalid"}]);
    for wrong in [
        vec![l.shared, l.first],
        vec![l.shared, l.second, l.hidden],
        vec![l.shared, l.second, l.first, l.hidden],
    ] {
        let refused = put(&crud, l.bob, &wrong, &matching).await;
        assert_problem(&refused, StatusCode::CONFLICT, "conflict");
        assert_eq!(refused.body["errors"], mismatch);
    }
    assert_eq!(crud.audit_count(ORDERS).await, 0);
    assert_eq!(etag(&crud.get(&user).await), tag);

    let before = versions(&crud, &l.accounts).await;
    let key = Uuid::now_v7().to_string();
    let saved = put(
        &crud,
        l.bob,
        &reversed,
        &[("if-match", &tag), ("idempotency-key", &key)],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());
    let saved_tag = etag(&saved);
    assert_ne!(saved_tag, tag);
    assert_eq!(shown(&saved), numbered(&reversed));
    let after = versions(&crud, &l.accounts).await;
    assert_eq!(after, [before[0] + 1, before[1], before[2] + 1, before[3]]);
    assert_eq!(crud.audit_count(ORDERS).await, 1);
    let details: Value = sqlx::query_scalar("select details from audit_event where action = $1")
        .bind(ORDERS)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    let ids = |list: &[Uuid]| json!(list.iter().map(Uuid::to_string).collect::<Vec<_>>());
    assert_eq!(
        details["diff"],
        json!([{"field": "assignment_ids", "before": ids(&[l.first, l.second, l.shared]), "after": ids(&reversed)}])
    );
    assert_eq!(details["params"], json!({"user": "bob@own.test"}));

    let again = put(&crud, l.bob, &reversed, &[("if-match", &saved_tag)]).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.summary());
    assert_eq!(etag(&again), saved_tag);
    assert_eq!(crud.audit_count(ORDERS).await, 1);
    assert_eq!(versions(&crud, &l.accounts).await, after);
    let old = put(&crud, l.bob, &reversed, &[("if-match", &tag)]).await;
    assert_problem(&old, StatusCode::PRECONDITION_FAILED, "precondition_failed");

    assign(&crud, l.accounts[3], (None, Some(l.sales)), 4).await;
    assert_eq!(etag(&crud.get(&user).await), saved_tag);
    let grown = put(
        &crud,
        l.bob,
        &[l.first, l.second, l.shared],
        &[("if-match", &saved_tag)],
    )
    .await;
    assert_problem(&grown, StatusCode::CONFLICT, "conflict");
    assert_eq!(crud.audit_count(ORDERS).await, 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_reorders_of_one_user_at_once_let_one_through() {
    let crud = Crud::new().await;
    let l = lines(&crud).await;
    let tag = etag(&crud.get(&format!("/users/{}", l.bob)).await);
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where id = $1 for update")
        .bind(l.bob)
        .execute(&mut *holder)
        .await
        .unwrap();
    let one = [l.shared, l.first, l.second];
    let two = [l.second, l.shared, l.first];
    let matching = [("if-match", tag.as_str())];
    let release = async {
        wait_for_waiters(&crud, 2).await;
        holder.commit().await.unwrap();
    };
    let (a, b, ()) = tokio::join!(
        put(&crud, l.bob, &one, &matching),
        put(&crud, l.bob, &two, &matching),
        release
    );
    let (winner, loser, order) = if a.status == StatusCode::OK {
        (a, b, one)
    } else {
        (b, a, two)
    };
    assert_eq!(winner.status, StatusCode::OK, "{}", winner.summary());
    assert_problem(
        &loser,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    assert_eq!(
        shown(&crud.get(&format!("/users/{}", l.bob)).await),
        numbered(&order)
    );
    assert_eq!(crud.audit_count(ORDERS).await, 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reorder_locks_the_user_then_the_accounts_then_the_assignments() {
    let crud = Crud::new().await;
    let l = lines(&crud).await;
    let user = format!("/users/{}", l.bob);
    let read = crud.get(&user).await;
    let tag = etag(&read);
    let mut held = l.accounts[..3].to_vec();
    held.sort();
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from sip_account where id = $1 for update")
        .bind(held[2])
        .execute(&mut *holder)
        .await
        .unwrap();
    let probe = async {
        wait_for_waiters(&crud, 1).await;
        let user_row = "select id from app_user where id = $1 for update nowait";
        assert!(!lockable(&crud, user_row, l.bob).await);
        let account_row = "select id from sip_account where id = $1 for update nowait";
        assert!(!lockable(&crud, account_row, held[0]).await);
        let line_row = "select id from assignment where id = $1 for update nowait";
        for line in [l.first, l.second, l.shared] {
            assert!(lockable(&crud, line_row, line).await);
        }
        let mut insert = crud.h.pool.begin().await.unwrap();
        sqlx::query("set local lock_timeout = '2s'")
            .execute(&mut *insert)
            .await
            .unwrap();
        sqlx::query(
            "insert into assignment (id, org_id, account_id, user_id, position) \
             values ($1, $2, $3, $4, 9)",
        )
        .bind(Uuid::now_v7())
        .bind(crud.h.scope.org_id())
        .bind(l.accounts[3])
        .bind(l.bob)
        .execute(&mut *insert)
        .await
        .expect("an assignment insert must not wait for the reorder");
        insert.commit().await.unwrap();
        holder.commit().await.unwrap();
    };
    let reversed = [l.shared, l.second, l.first];
    let matching = [("if-match", tag.as_str())];
    let (reply, ()) = tokio::join!(put(&crud, l.bob, &reversed, &matching), probe);
    assert_problem(&reply, StatusCode::CONFLICT, "conflict");
    let after = crud.get(&user).await;
    assert_eq!(etag(&after), tag);
    assert_eq!(&shown(&after)[..3], &shown(&read)[..]);
    assert_eq!(crud.audit_count(ORDERS).await, 0);
    crud.finish().await;
}
