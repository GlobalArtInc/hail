mod assets;
mod path;

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

pub use assets::Assets;
pub use path::{CONSOLE_PREFIX, CONSOLE_ROOT};

use crate::profile::if_none_match_hits;
use assets::{Asset, INDEX};
use path::{Target, classify};

pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
pub const PERMISSIONS_POLICY: &str = "accelerometer=(), camera=(), display-capture=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), midi=(), payment=(), serial=(), usb=()";
const PERMISSIONS_POLICY_HEADER: HeaderName = HeaderName::from_static("permissions-policy");
const CONSOLE_FILES: &str = "/console/{*path}";
const NOT_FOUND: &str = "not found";
const PLAIN_TEXT: &str = "text/plain; charset=utf-8";
const NO_CACHE: &str = "no-cache";

pub fn routes<S>(assets: Arc<Assets>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(CONSOLE_ROOT, get(serve))
        .route(CONSOLE_PREFIX, get(serve))
        .route(CONSOLE_FILES, get(serve))
        .route_layer(middleware::map_response(secure))
        .with_state(assets)
}

async fn serve(State(assets): State<Arc<Assets>>, uri: Uri, headers: HeaderMap) -> Response {
    let found = match classify(uri.path()) {
        Target::App => assets.get(INDEX),
        Target::File(path) => assets.get(path),
        Target::Missing => None,
    };
    match found {
        Some(asset) => respond(asset, &headers),
        None => not_found(),
    }
}

fn respond(asset: &Asset, headers: &HeaderMap) -> Response {
    let Ok(etag) = HeaderValue::from_str(&asset.etag) else {
        tracing::error!("cannot encode the ETag of a console file");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let cache_control = HeaderValue::from_static(asset.cache_control);
    if if_none_match_hits(headers, &asset.etag) {
        return (
            StatusCode::NOT_MODIFIED,
            [(header::ETAG, etag), (header::CACHE_CONTROL, cache_control)],
        )
            .into_response();
    }
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(asset.content_type),
            ),
            (header::ETAG, etag),
            (header::CACHE_CONTROL, cache_control),
        ],
        asset.body,
    )
        .into_response()
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(PLAIN_TEXT)),
            (header::CACHE_CONTROL, HeaderValue::from_static(NO_CACHE)),
        ],
        NOT_FOUND,
    )
        .into_response()
}

async fn secure(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        PERMISSIONS_POLICY_HEADER,
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    response
}
