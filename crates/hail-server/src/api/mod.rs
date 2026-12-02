mod device;

use axum::Router;
use axum::http::{HeaderValue, header};
use axum::middleware;
use axum::response::Response;
use axum::routing::get;

use crate::auth;
use crate::tokens::TokenService;

pub const DEVICE_PATH: &str = "/api/v1/me/device";
const NO_STORE: &str = "no-store";

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    response
}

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
        .layer(middleware::map_response(no_store))
        .with_state(tokens)
}
