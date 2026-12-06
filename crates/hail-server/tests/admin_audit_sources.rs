mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use admin_sip_support::{Admin, PEER};
use axum::http::{Method, StatusCode};
use hail_server::admin::{METHOD_PATH, METHODS_PATH, ORDER_PATH, POLICY_ORG_PATH};
use hail_server::store::auth_methods::{self, MethodRow};
use serde_json::{Value, json};

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn policy_and_method_changes_record_the_client_address() {
    let a = Admin::new().await;
    auth_methods::ensure_default_password_method(&a.h.pool, &a.h.scope)
        .await
        .unwrap();
    let corp = MethodRow {
        id: "corp".to_owned(),
        kind: "oidc".to_owned(),
        label: "Corp".to_owned(),
        enabled: true,
        position: 1,
        config: json!({}),
    };
    auth_methods::create(&a.h.pool, &a.h.scope, &corp)
        .await
        .unwrap();

    let policy = a.get(POLICY_ORG_PATH).await;
    let saved = a
        .call(
            Method::PUT,
            POLICY_ORG_PATH,
            Some(&json!({"settings": {"max_accounts": 3}, "locked_keys": []})),
            policy.body["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());

    let methods = a.get(METHODS_PATH).await;
    let local = methods.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "local")
        .unwrap();
    let renamed = a
        .call(
            Method::PATCH,
            &METHOD_PATH.replace("{id}", "local"),
            Some(&json!({"label": "Staff account"})),
            local["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.summary());
    let ordered = a
        .call(
            Method::PUT,
            ORDER_PATH,
            Some(&json!({"method_ids": ["corp", "local"]})),
            None,
            None,
        )
        .await;
    assert_eq!(ordered.status, StatusCode::OK, "{}", ordered.summary());

    let client = PEER.split(':').next().unwrap();
    for action in [
        "policy.updated",
        "method.updated",
        "auth_method_order.updated",
    ] {
        let details: Vec<Value> =
            sqlx::query_scalar("select details from audit_event where action = $1")
                .bind(action)
                .fetch_all(&a.h.pool)
                .await
                .unwrap();
        assert_eq!(details.len(), 1, "{action}");
        assert_eq!(details[0]["client_address"], client, "{action}");
        assert!(details[0]["request_id"].as_str().is_some(), "{action}");
    }
    a.finish().await;
}
