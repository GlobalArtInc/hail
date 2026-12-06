mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use admin_sip_support::{
    ACCOUNTS, ASSIGNMENTS, Admin, SERVERS, account_body, field_errors, path, server_body,
};
use admin_support::{assert_problem, sign_in};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use uuid::Uuid;

async fn group(a: &Admin, name: &str) -> String {
    let id = Uuid::now_v7();
    sqlx::query("insert into app_group (id, org_id, name) values ($1, $2, $3)")
        .bind(id)
        .bind(a.h.scope.org_id())
        .bind(name)
        .execute(&a.h.pool)
        .await
        .unwrap();
    id.to_string()
}

fn assignee(kind: &str, id: &str) -> Value {
    json!({"assignee": {"type": kind, "id": id}})
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn assignments_follow_the_account_etag_and_their_own() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let first = a.account(&server, "1001", "secret-1").await;
    let second = a.account(&server, "1002", "secret-2").await;
    let user = a.h.user("bob@own.test").await.to_string();
    let sales = group(&a, "Sales").await;
    let url = format!("{}/assignments", path(ACCOUNTS, &first));

    let reply = a
        .call(
            Method::POST,
            &url,
            Some(&assignee("user", &user)),
            None,
            None,
        )
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let reply = a
        .call(
            Method::POST,
            &url,
            Some(&assignee("user", &user)),
            Some("\"x\""),
            None,
        )
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let reply = a
        .call(
            Method::POST,
            &url,
            Some(&assignee("user", &user)),
            first["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    assert_eq!(reply.body["position"], 1);
    assert_eq!(
        reply.body["assignee"],
        json!({"type": "user", "id": user, "name": "bob@own.test"})
    );
    let direct = reply.body;
    let account = a.get(&path(ACCOUNTS, &first)).await.body;
    assert_ne!(account["etag"], first["etag"]);
    assert_eq!(account["assignments"], json!([direct]));
    let reply = a
        .call(
            Method::POST,
            &url,
            Some(&assignee("user", &user)),
            account["etag"].as_str(),
            None,
        )
        .await;
    assert_problem(&reply, StatusCode::CONFLICT, "assignment_exists");
    let reply = a
        .call(
            Method::POST,
            &url,
            Some(&assignee("group", &Uuid::now_v7().to_string())),
            account["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(
        field_errors(&reply),
        [("assignee".to_owned(), "invalid".to_owned())]
    );
    let far = json!({"assignee": {"type": "group", "id": sales}, "position": 1_000_001});
    let reply = a
        .call(
            Method::POST,
            &url,
            Some(&far),
            account["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(
        field_errors(&reply),
        [("position".to_owned(), "out_of_range".to_owned())]
    );

    let other = format!("{}/assignments", path(ACCOUNTS, &second));
    let reply = a
        .call(
            Method::POST,
            &other,
            Some(&assignee("user", &user)),
            second["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(reply.body["position"], 2, "{}", reply.summary());
    let body = json!({"assignee": {"type": "group", "id": sales}, "position": 7});
    let current = a.get(&path(ACCOUNTS, &second)).await.body;
    let shared = a
        .call(
            Method::POST,
            &other,
            Some(&body),
            current["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(shared.body["position"], 7);
    assert_eq!(shared.body["assignee"]["member_count"], 0);

    let item = path(ASSIGNMENTS, &direct);
    let reply = a
        .call(
            Method::PATCH,
            &item,
            Some(&json!({"position": 3})),
            None,
            None,
        )
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );
    let reply = a
        .call(
            Method::PATCH,
            &item,
            Some(&json!({"position": 3})),
            account["etag"].as_str(),
            None,
        )
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    for position in [0, 1_000_001] {
        let reply = a
            .call(
                Method::PATCH,
                &item,
                Some(&json!({"position": position})),
                direct["etag"].as_str(),
                None,
            )
            .await;
        assert_eq!(
            field_errors(&reply),
            [("position".to_owned(), "out_of_range".to_owned())]
        );
    }
    let moved = a
        .call(
            Method::PATCH,
            &item,
            Some(&json!({"position": 3})),
            direct["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.summary());
    assert_eq!(moved.body["position"], 3);
    let after = a.get(&path(ACCOUNTS, &first)).await.body;
    assert_ne!(after["etag"], account["etag"]);
    let reply = a
        .call(Method::DELETE, &item, None, direct["etag"].as_str(), None)
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let reply = a
        .call(
            Method::DELETE,
            &item,
            None,
            moved.body["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    assert_eq!(
        a.get(&path(ACCOUNTS, &first)).await.body["assignments"],
        json!([])
    );
    let unassigned = a.get(&format!("{ACCOUNTS}?unassigned=true")).await;
    assert_eq!(unassigned.body["total"], 1);
    assert_eq!(unassigned.body["items"][0]["id"], first["id"]);
    let current = a.get(&path(ACCOUNTS, &first)).await.body;
    let next = a
        .call(
            Method::POST,
            &url,
            Some(&assignee("group", &sales)),
            current["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(next.body["position"], 8, "{}", next.summary());
    let last = a
        .call(
            Method::PATCH,
            &path(ASSIGNMENTS, &next.body),
            Some(&json!({"position": 1_000_000})),
            next.body["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(last.body["position"], 1_000_000, "{}", last.summary());

    let audit = a.audit().await;
    for action in [
        "assignment.created",
        "assignment.updated",
        "assignment.deleted",
    ] {
        assert!(audit.contains(action), "{action}");
    }
    assert!(
        audit.contains(r#"{"after": 3, "field": "position", "before": 1}"#),
        "{audit}"
    );
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_idempotency_key_replays_the_first_answer_and_refuses_another_body() {
    let a = Admin::new().await;
    let key = Uuid::now_v7().to_string();
    let body = server_body("Main", "pbx.own.test");
    let first = a
        .call(Method::POST, SERVERS, Some(&body), None, Some(&key))
        .await;
    assert_eq!(first.status, StatusCode::CREATED);
    assert!(first.headers.get("idempotency-replayed").is_none());
    let again = a
        .call(Method::POST, SERVERS, Some(&body), None, Some(&key))
        .await;
    assert_eq!(again.status, StatusCode::CREATED);
    assert_eq!(again.headers["idempotency-replayed"], "true");
    assert_eq!(again.body, first.body);
    let other = server_body("Other", "pbx.own.test");
    let reply = a
        .call(Method::POST, SERVERS, Some(&other), None, Some(&key))
        .await;
    assert_problem(&reply, StatusCode::CONFLICT, "idempotency_conflict");
    let reply = a
        .call(Method::POST, SERVERS, Some(&body), None, Some("not-a-uuid"))
        .await;
    assert_problem(&reply, StatusCode::BAD_REQUEST, "bad_request");
    assert_eq!(a.count("select count(*) from sip_server").await, 1);

    let server = first.body;
    let account = account_body(&server, "1001", "secret-1");
    let key = Uuid::now_v7().to_string();
    a.faulty.hold_puts(2);
    let (left, right) = tokio::join!(
        a.call(Method::POST, ACCOUNTS, Some(&account), None, Some(&key)),
        a.call(Method::POST, ACCOUNTS, Some(&account), None, Some(&key)),
    );
    a.faulty.release_puts();
    assert_eq!(left.status, StatusCode::CREATED, "{}", left.summary());
    assert_eq!(right.status, StatusCode::CREATED, "{}", right.summary());
    assert_eq!(left.body["id"], right.body["id"]);
    assert_eq!(a.count("select count(*) from sip_account").await, 1);
    assert_eq!(a.secrets().await, 1);
    let mut changed = account.clone();
    changed["password"] = json!("secret-2");
    let reply = a
        .call(Method::POST, ACCOUNTS, Some(&changed), None, Some(&key))
        .await;
    assert_problem(&reply, StatusCode::CONFLICT, "idempotency_conflict");
    assert_eq!(a.secrets().await, 1);

    let stored: Vec<Value> = sqlx::query_scalar("select response from admin_idempotency")
        .fetch_all(&a.h.pool)
        .await
        .unwrap();
    assert!(!format!("{stored:?}").contains("secret-1"));

    let assign = format!("{}/assignments", path(ACCOUNTS, &left.body));
    let user = a.h.user("bob@own.test").await.to_string();
    let key = Uuid::now_v7().to_string();
    let etag = left.body["etag"].as_str();
    let made = a
        .call(
            Method::POST,
            &assign,
            Some(&assignee("user", &user)),
            etag,
            Some(&key),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.summary());
    let replay = a
        .call(
            Method::POST,
            &assign,
            Some(&assignee("user", &user)),
            etag,
            Some(&key),
        )
        .await;
    assert_eq!(replay.status, StatusCode::CREATED, "{}", replay.summary());
    assert_eq!(replay.body, made.body);
    assert_eq!(a.count("select count(*) from assignment").await, 1);
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn expired_idempotency_keys_of_idle_sessions_are_purged() {
    let mut a = Admin::new().await;
    sqlx::query(
        "insert into admin_idempotency (org_id, session_id, key, fingerprint, created_at, \
         expires_at) select org_id, id, $1, decode(repeat('01', 32), 'hex'), \
         now() - interval '2 days', now() - interval '1 day' from session",
    )
    .bind(Uuid::now_v7())
    .execute(&a.h.pool)
    .await
    .unwrap();
    let expired = "select count(*) from admin_idempotency where expires_at <= now()";
    assert!(a.count(expired).await >= 1);
    let ada: Uuid = sqlx::query_scalar("select user_id from admin_role")
        .fetch_one(&a.h.pool)
        .await
        .unwrap();
    a.console = sign_in(&a.h, ada).await;
    let key = Uuid::now_v7().to_string();
    let body = server_body("Main", "pbx.own.test");
    let reply = a
        .call(Method::POST, SERVERS, Some(&body), None, Some(&key))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    assert_eq!(a.count(expired).await, 0);
    assert_eq!(a.count("select count(*) from admin_idempotency").await, 1);
    a.finish().await;
}
