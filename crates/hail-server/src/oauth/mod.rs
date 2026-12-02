mod challenge;
pub mod rate_limit;

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use hail_proto::auth::{
    ClientId, FormBody, OAuthError, OAuthErrorCode, RevokeRequest, TokenRequest,
};

use crate::config::{TokenConfig, TrustedProxies};
use crate::discovery::{CHALLENGE_PATH, REVOKE_PATH, TOKEN_PATH};
use crate::http::{self, BodyError, PeerAddr};
use crate::signin::SigninService;
use crate::tokens::client::{self, ClientHeaderError};
use crate::tokens::metrics::{ENDPOINT_REVOKE, ENDPOINT_TOKEN};
use crate::tokens::{GrantError, TokenError, TokenService};

use rate_limit::{ANY_CLIENT, Decision, LimitKey, RateLimiter};

pub const MAX_FORM_BYTES: usize = 16 * 1024;
pub const DEFAULT_CHALLENGE_FAILURES_PER_MINUTE: u32 = 20;
const FORM_TYPE: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";
const NO_STORE: &str = "no-store";
const NO_CACHE: &str = "no-cache";
const UNKNOWN_CLIENT: &str = "unknown";

#[derive(Debug, Clone)]
pub struct OAuthLimits {
    pub failed_attempts_per_minute: u32,
    pub requests_per_minute: u32,
    pub trusted_proxies: TrustedProxies,
}

impl OAuthLimits {
    pub fn new(config: &TokenConfig, trusted_proxies: TrustedProxies) -> OAuthLimits {
        OAuthLimits {
            failed_attempts_per_minute: config.failed_attempts_per_minute,
            requests_per_minute: config.requests_per_minute,
            trusted_proxies,
        }
    }
}

#[derive(Clone)]
pub struct OAuthState {
    tokens: TokenService,
    failures: Arc<RateLimiter>,
    requests: Arc<RateLimiter>,
    trusted_proxies: Arc<TrustedProxies>,
    signin: Option<SigninService>,
    challenge_failures: Arc<RateLimiter>,
}

impl OAuthState {
    pub fn new(tokens: TokenService, limits: OAuthLimits) -> OAuthState {
        OAuthState {
            tokens,
            failures: Arc::new(RateLimiter::per_minute(limits.failed_attempts_per_minute)),
            requests: Arc::new(RateLimiter::per_minute(limits.requests_per_minute)),
            trusted_proxies: Arc::new(limits.trusted_proxies),
            signin: None,
            challenge_failures: Arc::new(RateLimiter::per_minute(
                DEFAULT_CHALLENGE_FAILURES_PER_MINUTE,
            )),
        }
    }

    pub fn with_signin(
        mut self,
        signin: SigninService,
        challenge_failures_per_minute: u32,
    ) -> OAuthState {
        self.signin = Some(signin);
        self.challenge_failures = Arc::new(RateLimiter::per_minute(challenge_failures_per_minute));
        self
    }

    pub fn tokens(&self) -> &TokenService {
        &self.tokens
    }

    fn client_ip(&self, request: &Request) -> Option<IpAddr> {
        let peer = request
            .extensions()
            .get::<PeerAddr>()
            .map(|peer| peer.0.ip());
        rate_limit::client_ip(peer, request.headers(), &self.trusted_proxies)
    }

    fn limited(&self, decision: Decision) -> Option<Response> {
        let Decision::Limit { retry_after_secs } = decision else {
            return None;
        };
        self.tokens.metrics().rate_limited();
        Some(
            Failure {
                retry_after: Some(retry_after_secs),
                ..Failure::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    OAuthErrorCode::TemporarilyUnavailable,
                    "too many requests, retry later",
                )
            }
            .into_response(),
        )
    }

    fn count_failure(&self, key: LimitKey, response: &Response) {
        let status = response.status();
        if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
            self.failures.record(key, Instant::now());
        }
    }
}

pub fn router<S>(state: OAuthState) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let router = Router::new()
        .route(TOKEN_PATH, post(token))
        .route(REVOKE_PATH, post(revoke));
    let router = if state.signin.is_some() {
        router.route(CHALLENGE_PATH, post(challenge::challenge))
    } else {
        router
    };
    router.with_state(state)
}

fn no_store_headers() -> [(header::HeaderName, HeaderValue); 2] {
    [
        (header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE)),
        (header::PRAGMA, HeaderValue::from_static(NO_CACHE)),
    ]
}

fn json_response(status: StatusCode, body: Vec<u8>) -> Response {
    (
        status,
        no_store_headers(),
        [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
        body,
    )
        .into_response()
}

struct Failure {
    status: StatusCode,
    code: OAuthErrorCode,
    description: &'static str,
    retry_after: Option<u64>,
}

impl Failure {
    fn new(status: StatusCode, code: OAuthErrorCode, description: &'static str) -> Failure {
        Failure {
            status,
            code,
            description,
            retry_after: None,
        }
    }

    fn body(error: BodyError) -> Failure {
        match error {
            BodyError::Timeout => Failure::new(
                StatusCode::REQUEST_TIMEOUT,
                OAuthErrorCode::InvalidRequest,
                "the request body was not received in time",
            ),
            BodyError::Unreadable => {
                Failure::invalid_request("the request body is too large or unreadable")
            }
        }
    }

    fn invalid_request(description: &'static str) -> Failure {
        Failure::new(
            StatusCode::BAD_REQUEST,
            OAuthErrorCode::InvalidRequest,
            description,
        )
    }

    fn unavailable(error: &TokenError) -> Failure {
        if error.is_unavailable() {
            Failure {
                retry_after: Some(5),
                ..Failure::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    OAuthErrorCode::TemporarilyUnavailable,
                    "the server is temporarily unavailable",
                )
            }
        } else {
            Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                OAuthErrorCode::ServerError,
                "the server failed to process the request",
            )
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let error = OAuthError {
            error: self.code,
            error_description: Some(self.description.to_owned()),
            error_uri: None,
        };
        let body = match serde_json::to_vec(&error) {
            Ok(body) => body,
            Err(error) => {
                tracing::error!(%error, "cannot encode an OAuth error");
                return (self.status, no_store_headers()).into_response();
            }
        };
        let mut response = json_response(self.status, body);
        if let Some(seconds) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(FORM_TYPE))
}

async fn read_form(headers: &HeaderMap, body: Body) -> Result<String, Failure> {
    if !is_form(headers) {
        return Err(Failure::invalid_request(
            "the request body must be application/x-www-form-urlencoded",
        ));
    }
    let bytes = http::read_body(body, MAX_FORM_BYTES)
        .await
        .map_err(Failure::body)?;
    String::from_utf8(bytes.to_vec())
        .map_err(|_| Failure::invalid_request("the request body is not valid UTF-8"))
}

fn client_failure(error: ClientHeaderError) -> Failure {
    match error {
        ClientHeaderError::Missing => {
            Failure::invalid_request("the Hail-Client header is required for this client")
        }
        ClientHeaderError::Invalid => Failure::invalid_request("the Hail-Client header is invalid"),
    }
}

fn unknown_client() -> Failure {
    Failure::new(
        StatusCode::BAD_REQUEST,
        OAuthErrorCode::InvalidClient,
        "the client is not a Hail client",
    )
}

fn unsupported_grant() -> Failure {
    Failure::new(
        StatusCode::BAD_REQUEST,
        OAuthErrorCode::UnsupportedGrantType,
        "the grant type is not supported",
    )
}

fn grant_client(request: &TokenRequest) -> Option<&ClientId> {
    match request {
        TokenRequest::AuthorizationCode(grant) => Some(&grant.client_id),
        TokenRequest::RefreshToken(grant) => Some(&grant.client_id),
        TokenRequest::Unsupported => None,
    }
}

async fn token(State(state): State<OAuthState>, request: Request) -> Response {
    let address = state.client_ip(&request);
    if let Some(limited) = state.limited(
        state
            .requests
            .admit(LimitKey::new(address, ANY_CLIENT), Instant::now()),
    ) {
        return limited;
    }
    let (parts, body) = request.into_parts();
    let form = read_form(&parts.headers, body).await;
    let parsed = form
        .as_deref()
        .ok()
        .map(TokenRequest::from_form)
        .and_then(Result::ok);
    let client_label = parsed
        .as_ref()
        .and_then(grant_client)
        .map_or(UNKNOWN_CLIENT, client::label);
    let failure_key = LimitKey::new(address, client_label);
    if let Some(limited) = state.limited(state.failures.check(failure_key, Instant::now())) {
        return limited;
    }
    let response = issue(&state, form, parsed, &parts.headers).await;
    state.count_failure(failure_key, &response);
    response
}

async fn issue(
    state: &OAuthState,
    form: Result<String, Failure>,
    parsed: Option<TokenRequest>,
    headers: &HeaderMap,
) -> Response {
    let metrics = state.tokens.metrics();
    if let Err(failure) = form {
        metrics.rejected(ENDPOINT_TOKEN, "request");
        return failure.into_response();
    }
    let Some(request) = parsed else {
        metrics.rejected(ENDPOINT_TOKEN, "request");
        return Failure::invalid_request("the request body is not a valid token request")
            .into_response();
    };
    let Some(client_id) = grant_client(&request) else {
        metrics.rejected(ENDPOINT_TOKEN, "grant_type");
        return unsupported_grant().into_response();
    };
    if !client_id.is_known() {
        metrics.rejected(ENDPOINT_TOKEN, "client");
        return unknown_client().into_response();
    }
    let info = match client::for_client(client_id, headers) {
        Ok(info) => info,
        Err(error) => {
            metrics.rejected(ENDPOINT_TOKEN, "client_header");
            return client_failure(error).into_response();
        }
    };
    let issued = match &request {
        TokenRequest::AuthorizationCode(grant) => {
            state.tokens.exchange_code(grant, info.as_ref()).await
        }
        TokenRequest::RefreshToken(grant) => state.tokens.refresh(grant, info.as_ref()).await,
        TokenRequest::Unsupported => return unsupported_grant().into_response(),
    };
    match issued {
        Ok(issued) => match serde_json::to_vec(&issued.into_response()) {
            Ok(body) => json_response(StatusCode::OK, body),
            Err(error) => {
                tracing::error!(%error, "cannot encode a token response");
                Failure::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    OAuthErrorCode::ServerError,
                    "the server failed to process the request",
                )
                .into_response()
            }
        },
        Err(GrantError::Rejected(reason)) => {
            metrics.rejected(ENDPOINT_TOKEN, reason);
            Failure::new(
                StatusCode::BAD_REQUEST,
                OAuthErrorCode::InvalidGrant,
                "the grant is invalid, expired or revoked",
            )
            .into_response()
        }
        Err(GrantError::MissingClientInfo) => {
            metrics.rejected(ENDPOINT_TOKEN, "client_header");
            client_failure(ClientHeaderError::Missing).into_response()
        }
        Err(GrantError::Failed(error)) => {
            metrics.rejected(ENDPOINT_TOKEN, "server");
            tracing::error!(error = %error, "token request failed");
            Failure::unavailable(&error).into_response()
        }
    }
}

async fn revoke(State(state): State<OAuthState>, request: Request) -> Response {
    let address = state.client_ip(&request);
    if let Some(limited) = state.limited(
        state
            .requests
            .admit(LimitKey::new(address, ANY_CLIENT), Instant::now()),
    ) {
        return limited;
    }
    let (parts, body) = request.into_parts();
    let form = read_form(&parts.headers, body).await;
    let parsed = form
        .as_deref()
        .ok()
        .map(RevokeRequest::from_form)
        .and_then(Result::ok);
    let client_label = parsed
        .as_ref()
        .map_or(UNKNOWN_CLIENT, |request| client::label(&request.client_id));
    let failure_key = LimitKey::new(address, client_label);
    if let Some(limited) = state.limited(state.failures.check(failure_key, Instant::now())) {
        return limited;
    }
    let response = revoke_token(&state, form, parsed, &parts.headers).await;
    state.count_failure(failure_key, &response);
    response
}

async fn revoke_token(
    state: &OAuthState,
    form: Result<String, Failure>,
    parsed: Option<RevokeRequest>,
    headers: &HeaderMap,
) -> Response {
    let metrics = state.tokens.metrics();
    if let Err(failure) = form {
        metrics.rejected(ENDPOINT_REVOKE, "request");
        return failure.into_response();
    }
    let Some(request) = parsed else {
        metrics.rejected(ENDPOINT_REVOKE, "request");
        return Failure::invalid_request("the request body is not a valid revocation request")
            .into_response();
    };
    if !request.client_id.is_known() {
        metrics.rejected(ENDPOINT_REVOKE, "client");
        return unknown_client().into_response();
    }
    if let Err(error) = client::for_client(&request.client_id, headers) {
        metrics.rejected(ENDPOINT_REVOKE, "client_header");
        return client_failure(error).into_response();
    }
    match state
        .tokens
        .revoke(&request.client_id, &request.token)
        .await
    {
        Ok(outcome) => {
            tracing::debug!(outcome = outcome.label(), "revocation request handled");
            (StatusCode::OK, no_store_headers()).into_response()
        }
        Err(error) => {
            metrics.rejected(ENDPOINT_REVOKE, "server");
            tracing::error!(error = %error, "revocation request failed");
            Failure::unavailable(&error).into_response()
        }
    }
}
