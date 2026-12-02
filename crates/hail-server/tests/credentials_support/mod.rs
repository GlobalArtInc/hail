#![allow(dead_code)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::{Extension, Router};
use hail_proto::credentials::CredentialsResponse;
use hail_server::api::CredentialsApi;
use hail_server::config::CredentialsConfig;
use hail_server::http;
use hail_server::oauth::OAuthState;
use hail_server::secrets::{PURPOSE_SIP_ACCOUNT, SecretStore};
use hail_server::store::sip_accounts;
use serde_json::Value;
use uuid::Uuid;

use crate::profile_support::{account, server};
use crate::tokens_support::{DESKTOP_CLIENT, Harness, Reply, app_state, limits, send};

pub const PASSWORD: &str = "pbx-secret-5e1c-90";
pub const SHARED_PASSWORD: &str = "shared-line-7b2d";
pub const DELIVERED: &str = "credentials_delivered";
pub const DENIED: &str = "credentials_denied";

pub fn uri(id: &str) -> String {
    format!("/api/v1/me/accounts/{id}/credentials")
}

pub fn api_with(h: &Harness, config: &CredentialsConfig, secrets: Arc<dyn SecretStore>) -> Router {
    http::app_router_with(
        app_state(h.pool.clone()),
        OAuthState::new(h.tokens.clone(), limits(10_000, 100_000)),
        CredentialsApi::new(config),
        true,
    )
    .layer(Extension(secrets))
}

pub fn api(h: &Harness) -> Router {
    api_with(h, &CredentialsConfig::default(), h.secrets.clone())
}

pub fn request(
    method: &str,
    access: &str,
    id: &str,
    client: Option<&str>,
    body: Option<(&str, &str)>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri(id))
        .header(header::AUTHORIZATION, format!("Bearer {access}"));
    if let Some(client) = client {
        builder = builder.header("Hail-Client", client);
    }
    match body {
        Some((media, text)) => builder
            .header(header::CONTENT_TYPE, media)
            .body(Body::from(text.to_owned()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

pub async fn fetch(api: &Router, access: &str, id: impl ToString) -> Reply {
    let id = id.to_string();
    send(
        api,
        request("POST", access, &id, Some(DESKTOP_CLIENT), None),
    )
    .await
}

pub fn outcome(reply: &Reply) -> String {
    format!("{} {}", reply.status, reply.body["code"])
}

pub fn assert_never_cached(reply: &Reply) {
    assert_eq!(
        reply.headers[header::CACHE_CONTROL],
        "no-store",
        "{}",
        outcome(reply)
    );
    assert_eq!(
        reply.headers[header::PRAGMA],
        "no-cache",
        "{}",
        outcome(reply)
    );
}

pub fn delivered(reply: &Reply) -> CredentialsResponse {
    assert_eq!(reply.status, StatusCode::OK, "{}", outcome(reply));
    assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
    assert_never_cached(reply);
    let response: CredentialsResponse = serde_json::from_str(reply.raw())
        .map_err(|_| "the credentials response does not parse")
        .unwrap();
    assert!(response.validate().is_ok());
    assert!(!format!("{response:?}").contains(response.password.expose()));
    response
}

pub fn refused(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(reply.status, status, "{}", outcome(reply));
    assert_eq!(reply.body["code"], code);
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert!(reply.body.get("detail").is_none(), "{}", outcome(reply));
    assert_never_cached(reply);
    for secret in [PASSWORD, SHARED_PASSWORD] {
        assert!(
            !reply.raw().contains(secret),
            "a refusal carried a password"
        );
    }
}

pub async fn store_password(h: &Harness, account: Uuid, purpose: &str, password: &[u8]) -> String {
    let reference = h
        .secrets
        .put(&h.scope, purpose, password)
        .await
        .unwrap()
        .to_string();
    sip_accounts::set_secret_ref(&h.pool, &h.scope, account, Some(&reference))
        .await
        .unwrap();
    reference
}

pub async fn line(h: &Harness, aor: &str, password: Option<&str>) -> Uuid {
    let pbx = server(h, "pbx.example").await;
    let id = account(h, pbx, aor).await;
    if let Some(password) = password {
        store_password(h, id, PURPOSE_SIP_ACCOUNT, password.as_bytes()).await;
    }
    id
}

pub async fn audit_rows(h: &Harness, action: &str) -> Vec<(String, Option<String>, Value)> {
    sqlx::query_as(
        "select actor, target, details from audit_event where action = $1 order by at, id",
    )
    .bind(action)
    .fetch_all(&h.pool)
    .await
    .unwrap()
}

pub async fn causes(h: &Harness) -> Vec<String> {
    audit_rows(h, DENIED)
        .await
        .into_iter()
        .map(|(_, _, details)| details["reason"].as_str().unwrap_or_default().to_owned())
        .collect()
}

pub async fn session_of(h: &Harness, device_id: &str) -> Uuid {
    sqlx::query_scalar("select id from session where device_id = $1")
        .bind(Uuid::parse_str(device_id).unwrap())
        .fetch_one(&h.pool)
        .await
        .unwrap()
}

pub async fn foreign_account(h: &Harness) -> Uuid {
    let (org, pbx, line, user) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    for (sql, id) in [
        (
            "insert into organisation (id, name, slug) values ($1, 'Other', 'other')",
            org,
        ),
        (
            "insert into sip_server (id, org_id, domain) values ($1, $2, 'pbx.other')",
            pbx,
        ),
        (
            "insert into app_user (id, org_id, email) values ($1, $2, 'ada@other.test')",
            user,
        ),
    ] {
        sqlx::query(sql)
            .bind(id)
            .bind(org)
            .execute(&h.pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "insert into sip_account (id, org_id, sip_server_id, aor, secret_ref) \
         values ($1, $2, $3, 'sip:9@pbx.other', $4)",
    )
    .bind(line)
    .bind(org)
    .bind(pbx)
    .bind(Uuid::now_v7().to_string())
    .execute(&h.pool)
    .await
    .unwrap();
    sqlx::query("insert into assignment (id, org_id, account_id, user_id) values ($1, $2, $3, $4)")
        .bind(Uuid::now_v7())
        .bind(org)
        .bind(line)
        .bind(user)
        .execute(&h.pool)
        .await
        .unwrap();
    line
}

pub async fn break_delivery_audit(h: &Harness) {
    for sql in [
        "create function s9_audit_down() returns trigger language plpgsql as $$ \
         begin raise exception 'audit is down'; end $$",
        "create trigger s9_audit_down before insert on audit_event for each row \
         when (new.action = 'credentials_delivered') execute function s9_audit_down()",
    ] {
        sqlx::query(sql).execute(&h.pool).await.unwrap();
    }
}
