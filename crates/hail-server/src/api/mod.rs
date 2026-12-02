mod device;

use axum::Router;
use axum::middleware;
use axum::routing::get;

use crate::auth;
use crate::tokens::TokenService;

pub const DEVICE_PATH: &str = "/api/v1/me/device";

pub fn router<S>(tokens: TokenService) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(DEVICE_PATH, get(device::show).put(device::replace))
        .route_layer(middleware::from_fn_with_state(
            tokens.clone(),
            auth::require,
        ))
        .with_state(tokens)
}
