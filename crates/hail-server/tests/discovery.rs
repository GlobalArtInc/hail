use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use hail_proto::discovery::{DiscoveryDocument, EndpointName};
use hail_server::config::DiscoveryConfig;
use hail_server::discovery::{
    AUTHORIZE_PATH, AuthMethodPlugin, CACHE_CONTROL, CHALLENGE_PATH, DISCOVERY_PATH, DevMode,
    DiscoveryState, DiscoveryTiming, MethodRow, MethodRows, MethodSource, NoMethods,
    PasswordPlugin, PluginRegistry, REVOKE_PATH, SourceError, StaticMethods, TOKEN_PATH,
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

struct CountingSource {
    rows: Vec<MethodRow>,
    calls: Arc<AtomicUsize>,
    delay: Duration,
    fail: bool,
}

fn counting(
    rows: Vec<MethodRow>,
    delay: Duration,
    fail: bool,
) -> (Arc<CountingSource>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let source = CountingSource {
        rows,
        calls: calls.clone(),
        delay,
        fail,
    };
    (Arc::new(source), calls)
}

impl MethodSource for CountingSource {
    fn list_enabled_ordered(&self) -> MethodRows<'_> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            tokio::time::sleep(self.delay).await;
            if self.fail {
                Err(SourceError::new("database is down"))
            } else {
                Ok(self.rows.clone())
            }
        })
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

const NO_CACHE: DiscoveryTiming = DiscoveryTiming {
    ttl: Duration::ZERO,
    failure_ttl: Duration::ZERO,
    source_timeout: Duration::from_secs(2),
};

fn router_with(source: Arc<dyn MethodSource>, dev_mode: DevMode) -> Router {
    router_full(
        source,
        dev_mode,
        DiscoveryConfig::new(ISSUER.parse().unwrap()),
        NO_CACHE,
    )
}

fn router_timed(source: Arc<dyn MethodSource>, timing: DiscoveryTiming) -> Router {
    router_full(
        source,
        DevMode::default(),
        DiscoveryConfig::new(ISSUER.parse().unwrap()),
        timing,
    )
}

fn router_full(
    source: Arc<dyn MethodSource>,
    dev_mode: DevMode,
    config: DiscoveryConfig,
    timing: DiscoveryTiming,
) -> Router {
    router_state(
        DiscoveryState::new(config, source, PluginRegistry::stage_one(), dev_mode)
            .with_timing(timing),
    )
}

fn router_state(discovery: DiscoveryState) -> Router {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    http::main_router(
        AppState {
            pool,
            metrics: Arc::new(Metrics::new().unwrap()),
            readiness: Arc::new(Readiness::new()),
            discovery,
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
    assert_eq!(CACHE_CONTROL, "public, max-age=300");
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();

    let (status, not_modified, body) = send(&app, Method::GET, &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(not_modified[header::ETAG], etag.as_str());
    assert_eq!(not_modified[header::CACHE_CONTROL], CACHE_CONTROL);

    let listed = format!("\"other\", {etag}");
    let weak = format!("W/{etag}");
    for matching in [listed.as_str(), weak.as_str(), "*"] {
        let (status, _, body) = send(&app, Method::GET, &[("if-none-match", matching)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{matching}");
        assert!(body.is_empty());
    }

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

#[tokio::test]
async fn head_content_length_equals_the_get_body_length() {
    let app = router(vec![row("local", "password", true, 0)]);
    let (_, get_headers, body) = send(&app, Method::GET, &[]).await;
    let (_, head_headers, head_body) = send(&app, Method::HEAD, &[]).await;
    assert!(head_body.is_empty());
    let expected = body.len().to_string();
    assert_eq!(head_headers[header::CONTENT_LENGTH], expected.as_str());
    assert_eq!(get_headers[header::CONTENT_LENGTH], expected.as_str());
}

#[tokio::test]
async fn request_headers_never_change_issuer_or_endpoints() {
    let app = router(vec![row("local", "password", true, 0)]);
    let (_, plain) = fetch(&app).await;
    let (status, _, spoofed) = send(
        &app,
        Method::GET,
        &[
            ("host", "evil.example"),
            ("x-forwarded-host", "evil.example"),
            ("x-forwarded-proto", "http"),
            ("forwarded", "host=evil.example;proto=http"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(spoofed, plain);
    let document = DiscoveryDocument::parse(&spoofed).unwrap();
    assert_eq!(document.issuer.as_str(), ISSUER);
    assert!(!spoofed.contains("evil.example"));
    for name in EndpointName::ALL {
        let url = document.endpoint_url(name).unwrap();
        assert_eq!(url.origin(), document.issuer.url().origin());
    }
}

#[tokio::test]
async fn endpoint_paths_are_the_public_constants() {
    let app = router(Vec::new());
    let (_, body) = fetch(&app).await;
    let endpoints = DiscoveryDocument::parse(&body).unwrap().endpoints;
    assert_eq!(endpoints.authorize.as_str(), AUTHORIZE_PATH);
    assert_eq!(endpoints.token.as_str(), TOKEN_PATH);
    assert_eq!(endpoints.challenge.as_str(), CHALLENGE_PATH);
    assert_eq!(endpoints.revoke.as_str(), REVOKE_PATH);
}

#[tokio::test]
async fn endpoints_resolve_from_the_origin_root() {
    let config = DiscoveryConfig::new("https://hail.example.com/prefix".parse().unwrap());
    let app = router_full(Arc::new(NoMethods), DevMode::default(), config, NO_CACHE);
    let (_, body) = fetch(&app).await;
    let document = DiscoveryDocument::parse(&body).unwrap();
    assert_eq!(document.issuer.as_str(), "https://hail.example.com/prefix");
    assert_eq!(
        document.endpoint_url(EndpointName::Token).unwrap().as_str(),
        "https://hail.example.com/oauth/token"
    );
}

#[tokio::test]
async fn oversized_and_duplicate_rows_are_skipped() {
    let mut long_label = row("long-label", "password", true, 1);
    long_label.label = "x".repeat(101);
    let mut second = row("dup", "password", true, 3);
    second.label = "second".to_owned();
    let mut longest_id = row(&"i".repeat(128), "password", true, 4);
    longest_id.label = "x".repeat(100);
    let app = router(vec![
        row(&"i".repeat(129), "password", true, 0),
        long_label,
        row("dup", "password", true, 2),
        second,
        longest_id,
    ]);
    let (_, body) = fetch(&app).await;
    let document = DiscoveryDocument::parse(&body).unwrap();
    let methods: Vec<_> = document
        .methods()
        .map(|method| (method.id.clone(), method.label.clone()))
        .collect();
    assert_eq!(
        methods,
        [
            ("dup".to_owned(), "label of dup".to_owned()),
            ("i".repeat(128), "x".repeat(100)),
        ]
    );
}

struct RenamingPlugin;

impl AuthMethodPlugin for RenamingPlugin {
    fn kind(&self) -> hail_proto::discovery::MethodType {
        hail_proto::discovery::MethodType::Password
    }

    fn flow(&self) -> hail_proto::discovery::Flow {
        hail_proto::discovery::Flow::Challenge
    }

    fn describe(
        &self,
        row: &MethodRow,
    ) -> Result<hail_proto::discovery::AuthMethod, hail_server::discovery::PluginError> {
        let mut method = PasswordPlugin.describe(row)?;
        method.id = "other".to_owned();
        Ok(method)
    }
}

#[tokio::test]
async fn a_plugin_that_changes_the_row_id_is_skipped() {
    let mut plugins = PluginRegistry::new();
    plugins.register(Arc::new(RenamingPlugin)).unwrap();
    let source = Arc::new(VerbatimRows(vec![row("local", "password", true, 0)]));
    let state = DiscoveryState::new(
        DiscoveryConfig::new(ISSUER.parse().unwrap()),
        source,
        plugins,
        DevMode::default(),
    )
    .with_timing(NO_CACHE);
    assert!(method_ids(&router_state(state)).await.is_empty());
}

#[test]
fn plugin_errors_do_not_contain_the_method_config() {
    for (id, label) in [("local", ""), ("", "Local")] {
        let mut blank = row(id, "password", true, 0);
        blank.label = label.to_owned();
        let error = PasswordPlugin.describe(&blank).unwrap_err().to_string();
        assert!(!error.contains(SECRET_CONFIG) && !error.contains("bind_password"));
    }
}

#[tokio::test]
async fn the_document_is_built_once_per_ttl_and_rebuilt_after_it() {
    let (source, calls) = counting(
        vec![row("local", "password", true, 0)],
        Duration::ZERO,
        false,
    );
    let timing = DiscoveryTiming {
        ttl: Duration::from_millis(200),
        ..NO_CACHE
    };
    let app = router_timed(source, timing);
    let (first, _) = fetch(&app).await;
    let (second, _) = fetch(&app).await;
    assert_eq!(first[header::ETAG], second[header::ETAG]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    fetch(&app).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn concurrent_requests_share_one_rebuild() {
    let (source, calls) = counting(
        vec![row("local", "password", true, 0)],
        Duration::from_millis(150),
        false,
    );
    let timing = DiscoveryTiming {
        ttl: Duration::from_secs(60),
        ..NO_CACHE
    };
    let app = router_timed(source, timing);
    let mut requests = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let app = app.clone();
        requests.spawn(async move { send(&app, Method::GET, &[]).await.0 });
    }
    while let Some(status) = requests.join_next().await {
        assert_eq!(status.unwrap(), StatusCode::OK);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn source_failures_are_cached_briefly_and_stay_503() {
    let (source, calls) = counting(Vec::new(), Duration::ZERO, true);
    let timing = DiscoveryTiming {
        failure_ttl: Duration::from_millis(200),
        ..NO_CACHE
    };
    let app = router_timed(source, timing);
    for _ in 0..2 {
        let (status, headers, _) = send(&app, Method::GET, &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    send(&app, Method::GET, &[]).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_source_that_does_not_answer_times_out_with_503() {
    let (source, _) = counting(Vec::new(), Duration::from_secs(30), false);
    let timing = DiscoveryTiming {
        source_timeout: Duration::from_millis(100),
        ..NO_CACHE
    };
    let app = router_timed(source, timing);
    let started = std::time::Instant::now();
    let (status, headers, _) = send(&app, Method::GET, &[]).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert!(started.elapsed() < Duration::from_secs(5));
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
