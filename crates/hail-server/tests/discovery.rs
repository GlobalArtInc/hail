use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use hail_proto::discovery::DiscoveryDocument;
use hail_server::config::DiscoveryConfig;
use hail_server::discovery::{
    CACHE_CONTROL, DISCOVERY_PATH, DevMode, DiscoveryState, MethodRow, MethodRows, MethodSource,
    NoMethods, PluginRegistry, SourceError, StaticMethods,
};
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use url::Url;

const ISSUER: &str = "https://hail.example.com";
const SECRET_CONFIG: &str = "super-secret-config-value";

struct VerbatimRows(Vec<MethodRow>);

impl MethodSource for VerbatimRows {
    fn list_enabled_ordered(&self) -> MethodRows<'_> {
        Box::pin(std::future::ready(Ok(self.0.clone())))
    }
}

struct BrokenSource;

impl MethodSource for BrokenSource {
    fn list_enabled_ordered(&self) -> MethodRows<'_> {
        Box::pin(std::future::ready(Err(SourceError::new(
            "database is down",
        ))))
    }
}

fn row(id: &str, kind: &str, enabled: bool, position: i32) -> MethodRow {
    MethodRow {
        id: id.to_owned(),
        kind: kind.to_owned(),
        label: format!("label of {id}"),
        enabled,
        position,
        config: serde_json::json!({ "bind_password": SECRET_CONFIG }),
    }
}

fn router_with(source: Arc<dyn MethodSource>, dev_mode: DevMode) -> Router {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    let config = DiscoveryConfig::new(ISSUER.parse().unwrap());
    http::main_router(
        AppState {
            pool,
            metrics: Arc::new(Metrics::new().unwrap()),
            readiness: Arc::new(Readiness::new()),
            discovery: DiscoveryState::new(config, source, PluginRegistry::stage_one(), dev_mode),
        },
        true,
    )
}

fn router(rows: Vec<MethodRow>) -> Router {
    router_with(Arc::new(VerbatimRows(rows)), DevMode::default())
}

async fn send(
    router: &Router,
    method: Method,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::builder().method(method).uri(DISCOVERY_PATH);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

async fn fetch(router: &Router) -> (HeaderMap, String) {
    let (status, headers, body) = send(router, Method::GET, &[]).await;
    assert_eq!(status, StatusCode::OK);
    (headers, body)
}

async fn method_ids(router: &Router) -> Vec<String> {
    let (_, body) = fetch(router).await;
    DiscoveryDocument::parse(&body)
        .unwrap()
        .methods()
        .map(|method| method.id.clone())
        .collect()
}

#[tokio::test]
async fn document_parses_round_trips_and_matches_the_schema_keys() {
    let app = router(vec![row("local", "password", true, 0)]);
    let (headers, body) = fetch(&app).await;
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");

    let document = DiscoveryDocument::parse(&body).unwrap();
    let source = Url::parse(&format!("{ISSUER}/.well-known/hail")).unwrap();
    document.verify_source(&source).unwrap();
    assert_eq!(serde_json::to_string(&document).unwrap(), body);
    assert_eq!(document.api, vec![1]);
    assert!(document.dpop_signing_alg_values_supported.is_none());
    let local = document.methods().next().unwrap();
    assert_eq!(local.r#type.as_str(), "password");
    assert_eq!(local.flow.as_str(), "challenge");
    assert_eq!(document.endpoints.token.as_str(), "/oauth/token");

    let schema: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../hail-proto/schema/discovery-document.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    for required in schema["required"].as_array().unwrap() {
        assert!(
            value.get(required.as_str().unwrap()).is_some(),
            "{required}"
        );
    }
}

#[tokio::test]
async fn disabled_methods_are_absent_and_the_rest_are_ordered() {
    let app = router(vec![
        row("zeta", "password", true, 1),
        row("off", "password", false, 0),
        row("beta", "password", true, 1),
        row("first", "password", true, -5),
    ]);
    assert_eq!(method_ids(&app).await, ["first", "beta", "zeta"]);
}

#[tokio::test]
async fn unknown_kinds_and_invalid_rows_are_skipped_without_failing() {
    let mut blank = row("blank", "password", true, 2);
    blank.label = "  ".to_owned();
    let app = router(vec![
        row("ldap-1", "ldap", true, 0),
        row("weird", "no-such-kind", true, 1),
        blank,
        row("local", "password", true, 3),
    ]);
    assert_eq!(method_ids(&app).await, ["local"]);
}

#[tokio::test]
async fn static_source_filters_and_orders_like_the_contract() {
    let source = StaticMethods::new(vec![
        row("b", "password", true, 1),
        row("off", "password", false, 0),
        row("a", "password", true, 1),
    ]);
    let ids: Vec<String> = source
        .list_enabled_ordered()
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, ["a", "b"]);
    assert!(NoMethods.list_enabled_ordered().await.unwrap().is_empty());
}

#[tokio::test]
async fn etag_is_stable_per_state_and_changes_with_the_methods() {
    let one = router(vec![row("local", "password", true, 0)]);
    let (first, _) = fetch(&one).await;
    let (second, _) = fetch(&one).await;
    assert_eq!(first[header::ETAG], second[header::ETAG]);
    let etag = first[header::ETAG].to_str().unwrap();
    assert!(etag.starts_with('"') && etag.ends_with('"') && !etag.starts_with("W/"));

    let two = router(vec![
        row("local", "password", true, 0),
        row("extra", "password", true, 1),
    ]);
    let (changed, _) = fetch(&two).await;
    assert_ne!(first[header::ETAG], changed[header::ETAG]);
}

#[tokio::test]
async fn cache_headers_and_conditional_requests() {
    let app = router(vec![row("local", "password", true, 0)]);
    let (headers, _) = fetch(&app).await;
    assert_eq!(headers[header::CACHE_CONTROL], CACHE_CONTROL);
    assert_eq!(CACHE_CONTROL, "public, max-age=60");
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();

    let (status, not_modified, body) = send(&app, Method::GET, &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(not_modified[header::ETAG], etag.as_str());
    assert_eq!(not_modified[header::CACHE_CONTROL], CACHE_CONTROL);

    let listed = format!("\"other\", {etag}");
    let (status, _, _) = send(&app, Method::GET, &[("if-none-match", &listed)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);

    let (status, _, body) = send(&app, Method::GET, &[("if-none-match", "\"stale\"")]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.is_empty());
}

#[tokio::test]
async fn head_has_headers_and_no_body_and_other_methods_are_refused() {
    let app = router(vec![row("local", "password", true, 0)]);
    let (_, get_headers, _) = send(&app, Method::GET, &[]).await;
    let (status, headers, body) = send(&app, Method::HEAD, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(headers[header::ETAG], get_headers[header::ETAG]);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");

    for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
        let (status, headers, _) = send(&app, method, &[]).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        let allow = headers[header::ALLOW].to_str().unwrap();
        assert!(allow.contains("GET") && allow.contains("HEAD"), "{allow}");
    }
}

#[tokio::test]
async fn dev_mode_is_always_present_and_follows_the_state() {
    for flag in [false, true] {
        let app = router_with(Arc::new(NoMethods), DevMode(flag));
        let (_, body) = fetch(&app).await;
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["dev_mode"], serde_json::Value::Bool(flag));
    }
}

#[tokio::test]
async fn method_config_never_reaches_the_response() {
    let app = router(vec![row("local", "password", true, 0)]);
    let (_, body) = fetch(&app).await;
    assert!(!body.contains(SECRET_CONFIG));
    assert!(!body.contains("bind_password"));
    assert!(!body.contains("config"));
}

#[tokio::test]
async fn a_failing_source_is_a_503_that_is_not_cached() {
    let app = router_with(Arc::new(BrokenSource), DevMode::default());
    let (status, headers, body) = send(&app, Method::GET, &[]).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert!(!headers.contains_key(header::ETAG));
    assert!(!body.contains("database is down"));
}

#[tokio::test]
async fn metrics_see_the_route_by_its_template() {
    let app = router(vec![row("local", "password", true, 0)]);
    fetch(&app).await;
    send(&app, Method::POST, &[]).await;
    let response = app
        .clone()
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = String::from_utf8(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains(r#"hail_http_requests_total{code="200",route="/.well-known/hail"} 1"#));
    assert!(body.contains(r#"hail_http_requests_total{code="405",route="/.well-known/hail"} 1"#));
}

fn serve_failure(env: &[(&str, &str)]) -> String {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hail-server"))
        .arg("serve")
        .env_clear()
        .env("HAIL_DATABASE_URL", "postgres://hail:hail@127.0.0.1:1/hail")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn serve_refuses_to_start_without_a_valid_public_url() {
    let missing = serve_failure(&[]);
    assert!(missing.contains("server.public_url"), "{missing}");
    assert!(missing.contains("required"), "{missing}");

    let insecure = serve_failure(&[("HAIL_SERVER_PUBLIC_URL", "http://hail.example.com")]);
    assert!(insecure.contains("server.public_url"), "{insecure}");
    assert!(insecure.contains("https"), "{insecure}");
}
