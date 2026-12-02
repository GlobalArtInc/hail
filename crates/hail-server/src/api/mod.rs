mod device;
mod profile;

use std::sync::Arc;

use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use tokio::sync::Semaphore;

use crate::auth;
use crate::config::DiscoveryConfig;
use crate::profile::ProfileSettings;
use crate::tokens::TokenService;

pub const DEVICE_PATH: &str = "/api/v1/me/device";
pub const PROFILE_PATH: &str = "/api/v1/me/profile";
const NO_STORE: &str = "no-store";

#[derive(Clone)]
struct BodyReaders(Arc<Semaphore>);

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    response
}

async fn no_store_on_failure(mut response: Response) -> Response {
    let status = response.status();
    if !status.is_success() && status != StatusCode::NOT_MODIFIED {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    }
    response
}

pub fn router<S>(
    tokens: TokenService,
    discovery: &DiscoveryConfig,
    readers: Arc<Semaphore>,
) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let device = Router::new()
        .route(DEVICE_PATH, get(device::show).put(device::replace))
        .route_layer(middleware::from_fn_with_state(
            tokens.clone(),
            auth::require,
        ))
        .layer(middleware::map_response(no_store))
        .layer(Extension(BodyReaders(readers)))
        .with_state(tokens.clone());
    let state = profile::ProfileState {
        tokens: tokens.clone(),
        settings: Arc::new(ProfileSettings::from_discovery(discovery)),
    };
    let profile = Router::new()
        .route(PROFILE_PATH, get(profile::show))
        .route_layer(middleware::from_fn_with_state(tokens, auth::require))
        .layer(middleware::map_response(no_store_on_failure))
        .with_state(state);
    device.merge(profile)
}
