mod limiter;
mod request;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{RawQuery, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Router, middleware};
use hail_proto::directory::{DirectoryEntry, DirectoryPage};
use uuid::Uuid;

use crate::auth::{self, AuthContext, problem};
use crate::store::StoreError;
use crate::store::avatars::{self, Sources};
use crate::store::directory::{self, Page};
use crate::tokens::TokenService;
pub(crate) use limiter::{Admission, Limiter};

pub const DIRECTORY_PATH: &str = "/api/v1/directory";
const JSON: &str = "application/json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectorySettings {
    pub per_user_per_minute: u32,
    pub tracked_users: usize,
    pub store_timeout: Duration,
    pub sources: Sources,
}

impl Default for DirectorySettings {
    fn default() -> DirectorySettings {
        DirectorySettings {
            per_user_per_minute: 120,
            tracked_users: 10_000,
            store_timeout: Duration::from_secs(5),
            sources: Sources::Uploads,
        }
    }
}

#[derive(Clone)]
pub struct DirectoryApi {
    limiter: Arc<Limiter>,
    store_timeout: Duration,
    sources: Sources,
}

impl DirectoryApi {
    pub fn new(settings: &DirectorySettings) -> DirectoryApi {
        DirectoryApi {
            limiter: Arc::new(Limiter::new(
                settings.per_user_per_minute,
                settings.tracked_users,
            )),
            store_timeout: settings.store_timeout,
            sources: settings.sources,
        }
    }
}

#[derive(Clone)]
struct DirectoryState {
    tokens: TokenService,
    api: DirectoryApi,
}

pub fn router<S>(tokens: TokenService, api: DirectoryApi) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(DIRECTORY_PATH, get(search))
        .route_layer(middleware::from_fn_with_state(
            tokens.clone(),
            auth::require,
        ))
        .layer(middleware::map_response(super::no_store))
        .with_state(DirectoryState { tokens, api })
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
        "Too many directory searches, retry later",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(retry_after_secs));
    response
}

fn store_failure(error: &StoreError) -> Response {
    tracing::error!(%error, "directory search failed");
    match error {
        StoreError::Unavailable(_) => auth::unavailable(),
        _ => internal(),
    }
}

async fn search(
    State(state): State<DirectoryState>,
    context: AuthContext,
    RawQuery(query): RawQuery,
) -> Response {
    let admission = state.api.limiter.admit(context.user_id(), Instant::now());
    if let Admission::Limit { retry_after_secs } = admission {
        return limited(retry_after_secs);
    }
    let search = match request::parse(query.as_deref()) {
        Ok(search) => search,
        Err(invalid) => return invalid.response(),
    };
    let lookup = async {
        let pool = state.tokens.pool();
        let page = directory::search(pool, context.scope(), &search).await?;
        let ids: Vec<Uuid> = page.entries.iter().map(|entry| entry.id).collect();
        let avatars = avatars::tokens(pool, context.scope(), &ids, state.api.sources).await?;
        Ok::<_, StoreError>((page, avatars))
    };
    let (page, avatars) = match tokio::time::timeout(state.api.store_timeout, lookup).await {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => return store_failure(&error),
        Err(_) => {
            tracing::error!("directory search timed out");
            return auth::unavailable();
        }
    };
    respond(page, avatars)
}

fn respond(page: Page, mut avatars: HashMap<Uuid, String>) -> Response {
    let next_cursor = match page.next.as_ref().map(request::encode) {
        None => None,
        Some(Some(cursor)) => Some(cursor),
        Some(None) => {
            tracing::error!("a directory position cannot be encoded as a cursor");
            return internal();
        }
    };
    let body = DirectoryPage {
        entries: page
            .entries
            .into_iter()
            .map(|entry| DirectoryEntry {
                id: entry.id.to_string(),
                name: entry.name,
                email: Some(entry.email),
                department: entry.department,
                extensions: entry.extensions,
                avatar: avatars.remove(&entry.id),
            })
            .collect(),
        next_cursor,
    };
    match serde_json::to_vec(&body) {
        Ok(body) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
            body,
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot encode a directory page");
            internal()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_limits_are_the_documented_ones() {
        let settings = DirectorySettings::default();
        assert_eq!(settings.per_user_per_minute, 120);
        assert_eq!(settings.tracked_users, 10_000);
    }
}
