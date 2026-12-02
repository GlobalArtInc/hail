use crate::auth::{
    AuthorizeQuery, ChallengeRequest, ChallengeResponse, OAuthError, RevokeRequest, TokenRequest,
    TokenResponse,
};
use crate::credentials::CredentialsResponse;
use crate::device::{Device, DeviceUpdate};
use crate::discovery::DiscoveryDocument;
use crate::events::EventsQuery;
use crate::problem::Problem;
use crate::profile::Profile;

#[utoipa::path(
    get,
    path = "/.well-known/hail",
    responses((status = 200, body = DiscoveryDocument, content_type = "application/json"))
)]
pub fn discovery() {}

#[utoipa::path(
    get,
    path = "/oauth/authorize",
    params(AuthorizeQuery),
    responses(
        (status = 302, description = "Redirect to the redirect_uri with code and state"),
        (status = 400, body = OAuthError, content_type = "application/json")
    )
)]
pub fn authorize() {}

#[utoipa::path(
    post,
    path = "/oauth/challenge",
    params(
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    request_body(content = ChallengeRequest, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, body = ChallengeResponse, content_type = "application/json"),
        (status = 400, body = OAuthError, content_type = "application/json"),
        (status = 401, body = OAuthError, content_type = "application/json"),
        (status = 403, body = OAuthError, content_type = "application/json"),
        (status = 429, body = OAuthError, content_type = "application/json",
            headers(("Retry-After" = String, description = "Seconds or HTTP date after which the client may retry"))),
        (status = 503, body = OAuthError, content_type = "application/json",
            headers(("Retry-After" = String, description = "Seconds or HTTP date after which the client may retry")))
    )
)]
pub fn challenge() {}

#[utoipa::path(
    post,
    path = "/oauth/token",
    params(
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    request_body(content = TokenRequest, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, body = TokenResponse, content_type = "application/json"),
        (status = 400, body = OAuthError, content_type = "application/json"),
        (status = 401, body = OAuthError, content_type = "application/json")
    )
)]
pub fn token() {}

#[utoipa::path(
    post,
    path = "/oauth/revoke",
    params(
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    request_body(content = RevokeRequest, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, description = "Token revoked or unknown"),
        (status = 400, body = OAuthError, content_type = "application/json")
    )
)]
pub fn revoke() {}

#[utoipa::path(
    get,
    path = "/api/v1/me/profile",
    params(
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, body = Profile, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\"")))
    )
)]
pub fn profile() {}

#[utoipa::path(
    post,
    path = "/api/v1/me/accounts/{id}/credentials",
    params(
        ("id" = String, Path),
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, body = CredentialsResponse, content_type = "application/json"),
        (status = 400, body = Problem, content_type = "application/problem+json",
            description = "invalid_body: the body is neither empty nor an empty JSON object"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\""))),
        (status = 403, body = Problem, content_type = "application/problem+json",
            description = "console_forbidden: console sessions never receive SIP credentials"),
        (status = 404, body = Problem, content_type = "application/problem+json",
            description = "account_not_found: the account does not exist or is not assigned to the user"),
        (status = 408, body = Problem, content_type = "application/problem+json",
            description = "body_timeout: the request body was not received in time"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "credential_mode_unsupported, no_credentials or account_unusable"),
        (status = 413, body = Problem, content_type = "application/problem+json",
            description = "body_too_large: the request body is too large or unreadable"),
        (status = 415, body = Problem, content_type = "application/problem+json",
            description = "unsupported_media_type: a non-empty body must be application/json"),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "rate_limited: too many credential requests for the session or the user",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry"))),
        (status = 500, body = Problem, content_type = "application/problem+json",
            description = "internal: the server failed to process the request"),
        (status = 503, body = Problem, content_type = "application/problem+json",
            description = "unavailable: the store or the audit log is temporarily unavailable",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry")))
    )
)]
pub fn credentials() {}

#[utoipa::path(
    get,
    path = "/api/v1/me/device",
    params(
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, body = Device, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\"")))
    )
)]
pub fn device() {}

#[utoipa::path(
    put,
    path = "/api/v1/me/device",
    params(
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    request_body(content = DeviceUpdate, content_type = "application/json"),
    responses(
        (status = 200, body = Device, content_type = "application/json"),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\"")))
    )
)]
pub fn update_device() {}

#[utoipa::path(
    get,
    path = "/api/v1/events",
    params(
        EventsQuery,
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    responses(
        (status = 101, description = "Upgrade to WebSocket"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\"")))
    )
)]
pub fn events() {}
