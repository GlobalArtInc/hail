mod avatar;
mod credentials;
mod device;
mod directory;
mod profile;

use std::sync::Arc;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Router};
use tokio::sync::Semaphore;

use crate::auth;
use crate::config::DiscoveryConfig;
use crate::profile::ProfileSettings;
use crate::store::avatars::Sources;
use crate::tokens::TokenService;

pub use avatar::{AVATAR_PATH, AvatarApi, AvatarSettings, router as avatar_router};
pub use credentials::{CredentialsApi, CredentialsMetrics, STORE_TIMEOUT};
pub(crate) use directory::{Admission, Limiter};
pub use directory::{DIRECTORY_PATH, DirectoryApi, DirectorySettings, router as directory_router};

pub const DEVICE_PATH: &str = "/api/v1/me/device";
pub const PROFILE_PATH: &str = "/api/v1/me/profile";
pub const CREDENTIALS_PATH: &str = "/api/v1/me/accounts/{id}/credentials";
const NO_STORE: &str = "no-store";
const NO_CACHE: &str = "no-cache";
const JSON: &str = "application/json";

#[derive(Clone)]
struct BodyReaders(Arc<Semaphore>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectPush(bool);

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(JSON))
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    response
}

pub(crate) async fn never_cached(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    headers.insert(header::PRAGMA, HeaderValue::from_static(NO_CACHE));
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
    credentials: CredentialsApi,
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
        .layer(Extension(BodyReaders(readers.clone())))
        .layer(Extension(DirectPush(discovery.direct_push)))
        .with_state(tokens.clone());
    let settings = Arc::new(ProfileSettings::from_discovery(discovery));
    let state = profile::ProfileState {
        tokens: tokens.clone(),
        settings: settings.clone(),
    };
    let profile = Router::new()
        .route(PROFILE_PATH, get(profile::show))
        .route_layer(middleware::from_fn_with_state(
            tokens.clone(),
            auth::require,
        ))
        .layer(middleware::map_response(no_store_on_failure))
        .with_state(state);
    let sources = Sources::for_apps(discovery.gravatar);
    let directory = directory::router(
        tokens.clone(),
        DirectoryApi::new(&DirectorySettings {
            sources,
            ..DirectorySettings::default()
        }),
    );
    let avatars = avatar::router(
        tokens.clone(),
        AvatarApi::new(&AvatarSettings {
            sources,
            ..AvatarSettings::default()
        }),
    );
    let delivery = Router::new()
        .route(
            CREDENTIALS_PATH,
            post(credentials::deliver).route_layer(middleware::from_fn_with_state(
                tokens.clone(),
                auth::require,
            )),
        )
        .layer(middleware::map_response(never_cached))
        .layer(Extension(BodyReaders(readers)))
        .with_state(credentials::CredentialsState {
            tokens,
            settings,
            api: credentials,
        });
    device
        .merge(profile)
        .merge(directory)
        .merge(avatars)
        .merge(delivery)
}
