use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum::{Router, middleware};
use uuid::Uuid;

use super::directory::{Admission, Limiter};
use crate::auth::{self, AuthContext, problem};
use crate::avatar::response;
use crate::http::OwnCacheControl;
use crate::store::{StoreError, avatars};
use crate::tokens::TokenService;

pub const AVATAR_PATH: &str = "/api/v1/users/{id}/avatar";
const NO_STORE: &str = "no-store";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarSettings {
    pub per_user_per_minute: u32,
    pub tracked_users: usize,
    pub store_timeout: Duration,
}

impl Default for AvatarSettings {
    fn default() -> AvatarSettings {
        AvatarSettings {
            per_user_per_minute: 600,
            tracked_users: 10_000,
            store_timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Clone)]
pub struct AvatarApi {
    limiter: Arc<Limiter>,
    store_timeout: Duration,
}

impl AvatarApi {
    pub fn new(settings: &AvatarSettings) -> AvatarApi {
        AvatarApi {
            limiter: Arc::new(Limiter::new(
                settings.per_user_per_minute,
                settings.tracked_users,
            )),
            store_timeout: settings.store_timeout,
        }
    }
}

#[derive(Clone)]
struct AvatarState {
    tokens: TokenService,
    api: AvatarApi,
}

pub fn router<S>(tokens: TokenService, api: AvatarApi) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(AVATAR_PATH, get(show))
        .route_layer(middleware::from_fn_with_state(
            tokens.clone(),
            auth::require,
        ))
        .layer(middleware::map_response(no_store_unless_controlled))
        .with_state(AvatarState { tokens, api })
}

async fn no_store_unless_controlled(mut response: Response) -> Response {
    if response.extensions().get::<OwnCacheControl>().is_none() {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    }
    response
}

fn internal() -> Response {
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "The server failed to process the request",
    )
}

fn limited(retry_after_secs: u64) -> Response {
    let mut response = problem(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many picture requests, retry later",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(retry_after_secs));
    response
}

fn not_found() -> Response {
    response::missing(problem(
        StatusCode::NOT_FOUND,
        "avatar_not_found",
        "The user has no picture",
    ))
}

fn store_failure(error: &StoreError) -> Response {
    tracing::error!(%error, "avatar lookup failed");
    match error {
        StoreError::Unavailable(_) => auth::unavailable(),
        _ => internal(),
    }
}

fn user_id(path: Result<Path<String>, PathRejection>) -> Option<Uuid> {
    let Path(text) = path.ok()?;
    if text.len() != uuid::fmt::Hyphenated::LENGTH {
        return None;
    }
    Uuid::try_parse(&text).ok()
}

async fn show(
    State(state): State<AvatarState>,
    context: AuthContext,
    id: Result<Path<String>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let admission = state.api.limiter.admit(context.user_id(), Instant::now());
    if let Admission::Limit { retry_after_secs } = admission {
        return limited(retry_after_secs);
    }
    let Some(user_id) = user_id(id) else {
        return not_found();
    };
    let lookup = avatars::for_active_user(state.tokens.pool(), context.scope(), user_id);
    let found = match tokio::time::timeout(state.api.store_timeout, lookup).await {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => return store_failure(&error),
        Err(_) => {
            tracing::error!("avatar lookup timed out");
            return auth::unavailable();
        }
    };
    let Some(avatar) = found else {
        return not_found();
    };
    response::image(avatar, query.as_deref(), &headers).unwrap_or_else(|| {
        tracing::error!("a stored avatar version cannot be sent as an ETag");
        internal()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_ids_are_hyphenated_uuids_only() {
        let id = Uuid::now_v7();
        assert_eq!(user_id(Ok(Path(id.to_string()))), Some(id));
        for bad in [
            id.simple().to_string(),
            id.braced().to_string(),
            "x".repeat(36),
            String::new(),
        ] {
            assert_eq!(user_id(Ok(Path(bad.clone()))), None, "{bad}");
        }
    }
}
