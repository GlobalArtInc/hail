#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use hail_proto::Secret;
use hail_proto::auth::{
    AuthorizationCodeGrant, ClientId, FormBody, RefreshTokenGrant, RevokeRequest, TokenRequest,
};
use hail_server::api::CredentialsApi;
use hail_server::config::TrustedProxies;
use hail_server::config::{CredentialsConfig, DiscoveryConfig, TokenConfig};
use hail_server::discovery::DiscoveryState;
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use hail_server::oauth::{OAuthLimits, OAuthState};
use hail_server::secrets::{PgSecretStore, SecretError, SecretFuture, SecretRef, SecretStore};
use hail_server::store::{self, OrgScope, users};
use hail_server::tokens::codes::s256_challenge;
use hail_server::tokens::{CodeParams, ManualClock, TokenService, TokenSettings};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;
use zeroize::Zeroizing;

use hail_server::serve::{ConnectionLimits, Servers};
use tokio::net::TcpListener;

use crate::common::TestDb;
use crate::common::secrets::{KEK_A, store};

pub const ISSUER: &str = "https://hail.example.com";
pub const DESKTOP_CLIENT: &str =
    r#"app="hail-desktop", version="1.0.0", core="1.0.0", platform=macos"#;
pub const CLI_CLIENT: &str = r#"app="hail-cli", version="1.0.0", core="1.0.0", platform=linux"#;

pub fn settings() -> TokenSettings {
    TokenSettings::new(&ISSUER.parse().unwrap(), &TokenConfig::default())
}

pub fn app_state(pool: PgPool) -> AppState {
    AppState {
        pool,
        metrics: Arc::new(Metrics::new().unwrap()),
        readiness: Arc::new(Readiness::new()),
        discovery: DiscoveryState::without_methods(DiscoveryConfig::new(ISSUER.parse().unwrap())),
    }
}

pub fn limits(failed_attempts_per_minute: u32, requests_per_minute: u32) -> OAuthLimits {
    OAuthLimits {
        failed_attempts_per_minute,
        requests_per_minute,
        trusted_proxies: TrustedProxies::default(),
        concurrent_bodies: http::MAX_CONCURRENT_BODIES,
    }
}

pub fn router(pool: PgPool, tokens: TokenService, limits: OAuthLimits) -> Router {
    http::app_router_with(
        app_state(pool),
        OAuthState::new(tokens, limits),
        CredentialsApi::new(&CredentialsConfig::default()),
        true,
    )
}

pub fn secret_store(pool: &PgPool) -> Arc<dyn SecretStore> {
    Arc::new(store(pool, KEK_A, &[]))
}

pub fn service_with(
    pool: &PgPool,
    clock: Arc<ManualClock>,
    secrets: Arc<dyn SecretStore>,
) -> TokenService {
    TokenService::new(pool.clone(), settings(), clock, secrets).unwrap()
}

pub async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

pub fn lazy_pool() -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap()
}

const SENSITIVE_FIELDS: [&str; 9] = [
    "access_token",
    "password",
    "refresh_token",
    "authorization_code",
    "code",
    "auth_session",
    "token",
    "handle",
    "hpke_public_key",
];

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
    raw: String,
}

fn redacted(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, field)| {
                    let shown = match field {
                        Value::String(text) if SENSITIVE_FIELDS.contains(&name.as_str()) => {
                            Value::String(format!("<redacted, {} chars>", text.len()))
                        }
                        other => redacted(other),
                    };
                    (name.clone(), shown)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redacted).collect()),
        other => other.clone(),
    }
}

impl Reply {
    pub fn new(status: StatusCode, headers: HeaderMap, raw: String) -> Reply {
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Reply {
            status,
            headers,
            body,
            raw,
        }
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn summary(&self) -> String {
        let shown = if self.body.is_null() {
            format!("<{} bytes, not JSON>", self.raw.len())
        } else {
            redacted(&self.body).to_string()
        };
        format!("status {}: {shown}", self.status.as_u16())
    }
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.summary())
    }
}

pub async fn send(router: &Router, request: Request<Body>) -> Reply {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let raw = String::from_utf8(bytes.to_vec()).expect("the response body is not UTF-8");
    Reply::new(status, headers, raw)
}

pub fn form_request(path: &str, form: &str, client: Option<&str>) -> Request<Body> {
    let mut builder =
        Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(client) = client {
        builder = builder.header("Hail-Client", client);
    }
    builder.body(Body::from(form.to_owned())).unwrap()
}

pub fn api_request(
    method: &str,
    access: &str,
    client: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri("/api/v1/me/device")
        .header(header::AUTHORIZATION, format!("Bearer {access}"));
    if let Some(client) = client {
        builder = builder.header("Hail-Client", client);
    }
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

pub fn verifier() -> String {
    format!("{}{}", Uuid::now_v7().simple(), Uuid::now_v7().simple())
}

pub fn code_form(client: &str, code: &Secret, verifier: &str, redirect: Option<&str>) -> String {
    TokenRequest::AuthorizationCode(AuthorizationCodeGrant {
        client_id: ClientId::from(client),
        code: code.clone(),
        code_verifier: Secret::new(verifier),
        redirect_uri: redirect.map(str::to_owned),
    })
    .to_form()
    .unwrap()
}

pub fn refresh_form(client: &str, refresh: &str) -> String {
    TokenRequest::RefreshToken(RefreshTokenGrant {
        client_id: ClientId::from(client),
        refresh_token: Secret::new(refresh),
    })
    .to_form()
    .unwrap()
}

pub fn revoke_form(client: &str, token: &str) -> String {
    RevokeRequest {
        client_id: ClientId::from(client),
        token: Secret::new(token),
        token_type_hint: None,
    }
    .to_form()
    .unwrap()
}

pub struct Issued {
    pub access: String,
    pub refresh: String,
    pub device_id: Option<String>,
}

pub struct Harness {
    pub database: TestDb,
    pub pool: PgPool,
    pub scope: OrgScope,
    pub clock: Arc<ManualClock>,
    pub secrets: Arc<PgSecretStore>,
    pub tokens: TokenService,
    pub router: Router,
}

impl Harness {
    pub async fn new(connections: u32) -> Harness {
        let (database, setup) = TestDb::migrated().await;
        setup.close().await;
        let pool = database.wide_pool(connections).await;
        let scope = store::ensure_single_organisation(&pool, "Own", "own")
            .await
            .unwrap();
        let clock = Arc::new(ManualClock::starting_now());
        let secrets = Arc::new(store(&pool, KEK_A, &[]));
        let tokens =
            TokenService::new(pool.clone(), settings(), clock.clone(), secrets.clone()).unwrap();
        let router = router(pool.clone(), tokens.clone(), limits(10_000, 100_000));
        Harness {
            database,
            pool,
            scope,
            clock,
            secrets,
            tokens,
            router,
        }
    }

    pub async fn user(&self, email: &str) -> Uuid {
        let user = users::NewUser {
            email: email.to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        };
        users::create(&self.pool, &self.scope, &user)
            .await
            .unwrap()
            .id
    }

    pub async fn code(
        &self,
        user_id: Uuid,
        client: &str,
        device_id: Option<&str>,
        redirect_uri: Option<&str>,
    ) -> (Secret, String) {
        let verifier = verifier();
        let code = self
            .tokens
            .issue_code(&CodeParams {
                client_id: ClientId::from(client),
                user_id,
                code_challenge: s256_challenge(&verifier),
                device_id: device_id.map(str::to_owned),
                redirect_uri: redirect_uri.map(str::to_owned),
            })
            .await
            .unwrap();
        (code, verifier)
    }

    pub async fn post(&self, path: &str, form: &str, client: Option<&str>) -> Reply {
        send(&self.router, form_request(path, form, client)).await
    }

    pub async fn exchange(&self, code: &Secret, verifier: &str, client: Option<&str>) -> Reply {
        self.post(
            "/oauth/token",
            &code_form("hail-desktop", code, verifier, None),
            client,
        )
        .await
    }

    pub async fn sign_in(&self, user_id: Uuid, device_id: Option<&str>) -> Issued {
        let (code, verifier) = self.code(user_id, "hail-desktop", device_id, None).await;
        let reply = self.exchange(&code, &verifier, Some(DESKTOP_CLIENT)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
        issued(&reply)
    }

    pub async fn refresh(&self, refresh: &str) -> Reply {
        self.post(
            "/oauth/token",
            &refresh_form("hail-desktop", refresh),
            Some(DESKTOP_CLIENT),
        )
        .await
    }

    pub async fn device(&self, access: &str) -> Reply {
        send(
            &self.router,
            api_request("GET", access, Some(DESKTOP_CLIENT), None),
        )
        .await
    }

    pub async fn audit_actions(&self) -> Vec<String> {
        sqlx::query_scalar("select action from audit_event order by at, id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    pub async fn audit_text(&self) -> String {
        let rows: Vec<String> = sqlx::query_scalar(
            "select actor || ' ' || action || ' ' || coalesce(target, '') || ' ' || details::text \
             from audit_event order by at, id",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();
        rows.join("\n")
    }

    pub async fn finish(self) {
        drop(self.router);
        drop(self.tokens);
        self.pool.close().await;
        self.database.drop_database().await;
    }
}

pub fn issued(reply: &Reply) -> Issued {
    Issued {
        access: reply.body["access_token"].as_str().unwrap().to_owned(),
        refresh: reply.body["refresh_token"].as_str().unwrap().to_owned(),
        device_id: reply.body["device_id"].as_str().map(str::to_owned),
    }
}

pub fn assert_not_cached(reply: &Reply) {
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(reply.headers[header::PRAGMA], "no-cache");
}

pub fn assert_invalid_token(reply: &Reply) {
    assert_eq!(
        reply.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        reply.summary()
    );
    assert_eq!(
        reply.headers[header::WWW_AUTHENTICATE],
        r#"Bearer error="invalid_token""#
    );
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert_eq!(reply.body["code"], "invalid_token");
}

pub fn assert_invalid_grant(reply: &Reply) {
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.summary());
    assert_eq!(reply.body["error"], "invalid_grant");
    assert_not_cached(reply);
}

pub async fn serve_router(router: Router) -> (SocketAddr, Servers) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut servers = Servers::new(ConnectionLimits::default());
    servers.spawn(listener, router);
    (address, servers)
}

pub struct HangingStore;

impl SecretStore for HangingStore {
    fn put<'a>(&'a self, _: &'a OrgScope, _: &'a str, _: &'a [u8]) -> SecretFuture<'a, SecretRef> {
        Box::pin(std::future::pending())
    }

    fn get<'a>(
        &'a self,
        _: &'a OrgScope,
        _: &'a str,
        _: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>> {
        Box::pin(std::future::pending())
    }

    fn replace<'a>(
        &'a self,
        _: &'a OrgScope,
        _: &'a str,
        _: &'a SecretRef,
        _: &'a [u8],
    ) -> SecretFuture<'a, ()> {
        Box::pin(std::future::pending())
    }

    fn delete<'a>(&'a self, _: &'a OrgScope, _: &'a str, _: &'a SecretRef) -> SecretFuture<'a, ()> {
        Box::pin(std::future::pending())
    }
}

pub struct FlakyStore {
    inner: PgSecretStore,
    down: std::sync::atomic::AtomicBool,
}

impl FlakyStore {
    pub fn new(inner: PgSecretStore) -> FlakyStore {
        FlakyStore {
            inner,
            down: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn set_down(&self, down: bool) {
        self.down.store(down, std::sync::atomic::Ordering::SeqCst);
    }

    fn is_down(&self) -> bool {
        self.down.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl SecretStore for FlakyStore {
    fn put<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, SecretRef> {
        self.inner.put(scope, purpose, plaintext)
    }

    fn get<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>> {
        if self.is_down() {
            return Box::pin(std::future::ready(Err(SecretError::NotFound)));
        }
        self.inner.get(scope, purpose, reference)
    }

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()> {
        self.inner.replace(scope, purpose, reference, plaintext)
    }

    fn delete<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, ()> {
        self.inner.delete(scope, purpose, reference)
    }
}
