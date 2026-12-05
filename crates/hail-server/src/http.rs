use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::extract::{FromRef, MatchedPath, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use sqlx::PgPool;
use tokio::sync::{Mutex, Semaphore};

use crate::admin::{Console, ConsoleSettings};
use crate::api::{self, CredentialsApi, CredentialsMetrics};
use crate::discovery::{self, DiscoveryState};
use crate::metrics::Metrics;
use crate::oauth::{self, OAuthState};
use crate::tokens::TokenMetrics;

const READY_TIMEOUT: Duration = Duration::from_secs(2);
const READY_CACHE: Duration = Duration::from_secs(1);
const UNMATCHED_ROUTE: &str = "unmatched";

const STARTING: u8 = 0;
const SERVING: u8 = 1;
const DRAINING: u8 = 2;

pub const BODY_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_CONCURRENT_BODIES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerAddr(pub SocketAddr);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyError {
    Busy,
    Timeout,
    Unreadable,
}

pub async fn read_body(readers: &Semaphore, body: Body, limit: usize) -> Result<Bytes, BodyError> {
    if body.is_end_stream() {
        return Ok(Bytes::new());
    }
    let Ok(_permit) = readers.try_acquire() else {
        return Err(BodyError::Busy);
    };
    match tokio::time::timeout(BODY_TIMEOUT, to_bytes(body, limit)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(_)) => Err(BodyError::Unreadable),
        Err(_) => Err(BodyError::Timeout),
    }
}

pub struct Readiness {
    phase: AtomicU8,
    last_check: Mutex<Option<(Instant, bool)>>,
}

impl Readiness {
    pub fn new() -> Readiness {
        Readiness {
            phase: AtomicU8::new(STARTING),
            last_check: Mutex::new(None),
        }
    }

    pub fn set_serving(&self) {
        self.phase.store(SERVING, Ordering::SeqCst);
    }

    pub fn set_draining(&self) {
        self.phase.store(DRAINING, Ordering::SeqCst);
    }

    fn phase(&self) -> u8 {
        self.phase.load(Ordering::SeqCst)
    }

    async fn database_ready(&self, pool: &PgPool) -> bool {
        let mut last_check = self.last_check.lock().await;
        if let Some((checked_at, ready)) = *last_check
            && checked_at.elapsed() < READY_CACHE
        {
            return ready;
        }
        let ready = probe_database(pool).await;
        *last_check = Some((Instant::now(), ready));
        ready
    }
}

impl Default for Readiness {
    fn default() -> Readiness {
        Readiness::new()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub metrics: Arc<Metrics>,
    pub readiness: Arc<Readiness>,
    pub discovery: DiscoveryState,
}

impl FromRef<AppState> for DiscoveryState {
    fn from_ref(state: &AppState) -> DiscoveryState {
        state.discovery.clone()
    }
}

fn base_routes(serve_metrics: bool) -> Router<AppState> {
    let router = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route(discovery::DISCOVERY_PATH, get(discovery::discovery));
    if serve_metrics {
        router.route("/metrics", get(metrics))
    } else {
        router
    }
}

pub fn main_router(state: AppState, serve_metrics: bool) -> Router {
    with_instrumentation(base_routes(serve_metrics), state)
}

pub fn app_router_with(
    state: AppState,
    oauth: OAuthState,
    credentials: CredentialsApi,
    serve_metrics: bool,
) -> Router {
    let tokens = oauth.tokens().clone();
    let discovery = state.discovery.config.clone();
    let credential_metrics = credentials.metrics();
    let readers = oauth.body_readers();
    let console = Console::new(tokens.clone(), &state.discovery, ConsoleSettings::default());
    let router = base_routes(serve_metrics)
        .merge(oauth::router(oauth))
        .merge(console.routes())
        .merge(api::router(
            tokens.clone(),
            &discovery,
            readers,
            credentials,
        ))
        .layer(Extension(tokens.metrics()))
        .layer(Extension(credential_metrics));
    let router = console.guard(router);
    with_instrumentation(router, state)
}

pub fn metrics_router(state: AppState) -> Router {
    with_instrumentation(Router::new().route("/metrics", get(metrics)), state)
}

pub fn app_metrics_router(state: AppState, tokens: Arc<TokenMetrics>) -> Router {
    let router = Router::new()
        .route("/metrics", get(metrics))
        .layer(Extension(tokens));
    with_instrumentation(router, state)
}

pub fn app_metrics_router_with(
    state: AppState,
    tokens: Arc<TokenMetrics>,
    credentials: Arc<CredentialsMetrics>,
) -> Router {
    let router = Router::new()
        .route("/metrics", get(metrics))
        .layer(Extension(tokens))
        .layer(Extension(credentials));
    with_instrumentation(router, state)
}

fn with_instrumentation(router: Router<AppState>, state: AppState) -> Router {
    router
        .layer(middleware::from_fn_with_state(state.clone(), record))
        .with_state(state)
}

async fn record(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let route = request.extensions().get::<MatchedPath>().map_or_else(
        || UNMATCHED_ROUTE.to_owned(),
        |path| path.as_str().to_owned(),
    );
    let started = Instant::now();
    let response = next.run(request).await;
    state.metrics.observe_request(
        &route,
        response.status().as_u16(),
        started.elapsed().as_secs_f64(),
    );
    response
}

async fn healthz() -> &'static str {
    "ok"
}

async fn probe_database(pool: &PgPool) -> bool {
    let check = sqlx::query("select 1").execute(pool);
    match tokio::time::timeout(READY_TIMEOUT, check).await {
        Ok(Ok(_)) => true,
        Ok(Err(error)) => {
            tracing::warn!(%error, "readiness check failed");
            false
        }
        Err(_) => {
            tracing::warn!("readiness check timed out");
            false
        }
    }
}

fn unavailable(reason: &'static str) -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, reason).into_response()
}

async fn readyz(State(state): State<AppState>) -> Response {
    match state.readiness.phase() {
        STARTING => return unavailable("starting"),
        DRAINING => return unavailable("draining"),
        _ => {}
    }
    let database_ready = state.readiness.database_ready(&state.pool).await;
    if state.readiness.phase() == DRAINING {
        return unavailable("draining");
    }
    if database_ready {
        (StatusCode::OK, "ok").into_response()
    } else {
        unavailable("database unavailable")
    }
}

async fn metrics(
    State(state): State<AppState>,
    tokens: Option<Extension<Arc<TokenMetrics>>>,
    credentials: Option<Extension<Arc<CredentialsMetrics>>>,
) -> Response {
    let rendered = state.metrics.render(&state.pool).and_then(|mut body| {
        if let Some(Extension(tokens)) = tokens {
            body.extend(tokens.render()?);
        }
        if let Some(Extension(credentials)) = credentials {
            body.extend(credentials.render());
        }
        Ok(body)
    });
    match rendered {
        Ok(body) => ([(header::CONTENT_TYPE, Metrics::content_type())], body).into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot encode metrics");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
