use crate::auth::{
    AuthorizeQuery, ChallengeRequest, ChallengeResponse, OAuthError, RevokeRequest, TokenRequest,
    TokenResponse,
};
use crate::credentials::CredentialsResponse;
use crate::device::{Device, DeviceUpdate};
use crate::directory::{DirectoryPage, DirectoryQuery};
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
        (status = 200, body = String, content_type = "text/html",
            description = "The server's sign-in page for the method"),
        (status = 302, description = "Redirect to the registered redirect_uri with error, error_description, state and iss",
            headers(("Location" = String, description = "The redirect_uri with the error parameters"))),
        (status = 400, body = String, content_type = "text/html",
            description = "Unknown client or redirect_uri, or a malformed link; never redirected"),
        (status = 429, body = String, content_type = "text/html",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry")))
    )
)]
pub fn authorize() {}

#[utoipa::path(
    post,
    path = "/oauth/authorize",
    request_body(content = String, content_type = "application/x-www-form-urlencoded",
        description = "The sign-in page's form: client_id, auth_session and csrf_token, then the fields of the current step"),
    responses(
        (status = 200, body = String, content_type = "text/html",
            description = "The next step, or the same step with an error"),
        (status = 303, description = "Redirect to the registered redirect_uri with code, state and iss, or with error, error_description, state and iss",
            headers(("Location" = String, description = "The redirect_uri with the result parameters"))),
        (status = 400, body = String, content_type = "text/html",
            description = "Unknown, expired or finished sign-in page, or a malformed form"),
        (status = 403, body = String, content_type = "text/html",
            description = "The form was already used or did not come from the sign-in page"),
        (status = 408, body = String, content_type = "text/html",
            description = "The form did not arrive in time"),
        (status = 429, body = String, content_type = "text/html",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry"))),
        (status = 500, body = String, content_type = "text/html",
            description = "The server failed before it knew where to send the result"),
        (status = 503, body = String, content_type = "text/html",
            description = "The server is busy; the page may repeat the form",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry")))
    )
)]
pub fn authorize_form() {}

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
        (status = 400, body = Problem, content_type = "application/problem+json",
            description = "Not a WebSocket upgrade, a repeated parameter, a token in the query or an invalid Hail-Client header"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\""))),
        (status = 403, body = Problem, content_type = "application/problem+json",
            description = "An Origin header other than the issuer's origin"),
        (status = 405, body = Problem, content_type = "application/problem+json",
            description = "A method other than GET"),
        (status = 426, body = Problem, content_type = "application/problem+json",
            description = "The connection cannot be upgraded to WebSocket",
            headers(("Upgrade" = String, description = "websocket"))),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "Too many event streams for the session or the user",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry"))),
        (status = 503, body = Problem, content_type = "application/problem+json",
            description = "The replica is full, shutting down or cannot reach its database",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry")))
    )
)]
pub fn events() {}

#[utoipa::path(
    get,
    path = "/api/v1/directory",
    params(
        DirectoryQuery,
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, body = DirectoryPage, content_type = "application/json"),
        (status = 400, body = Problem, content_type = "application/problem+json",
            description = "invalid_request: a repeated or malformed parameter, search text over 64 characters or with control characters, a limit outside 1 to 50 or an invalid Hail-Client header; invalid_cursor: the cursor was not issued by this server"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\""))),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "rate_limited: too many directory searches by the user on this replica",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry"))),
        (status = 500, body = Problem, content_type = "application/problem+json",
            description = "internal: the server failed to process the request"),
        (status = 503, body = Problem, content_type = "application/problem+json",
            description = "unavailable: the directory is temporarily unavailable",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry")))
    )
)]
pub fn directory() {}

#[utoipa::path(
    get,
    path = "/api/v1/users/{id}/avatar",
    params(
        ("id" = String, Path, description = "The user id, as in the directory entry or the profile user"),
        ("v" = Option<String>, Query, description = "The avatar token from the directory entry or the profile user"),
        ("If-None-Match" = Option<String>, Header, description = "The ETag of a picture already held"),
        ("Hail-Client" = Option<String>, Header, description = "RFC 9651 dictionary with app, version, core, platform and caps; required for the app client IDs")
    ),
    security(("bearer" = [])),
    responses(
        (status = 200, description = "A 256 x 256 JPEG of an active user of the organisation: the picture uploaded in the console, or, when the server has Gravatar on and the user has no uploaded picture, the user's Gravatar picture as stored by the server",
            content(("image/jpeg")),
            headers(
                ("ETag" = String, description = "In quotes: the avatar token for an uploaded picture; for a Gravatar picture the token, a dot and a digest of the stored bytes, so it changes when the picture does while the token stays"),
                ("Cache-Control" = String, description = "private, max-age=31536000, immutable when v is the current token of an uploaded picture, otherwise private, max-age=86400, which includes every Gravatar picture"),
                ("X-Content-Type-Options" = String, description = "nosniff"),
                ("Content-Security-Policy" = String, description = "default-src 'none'")
            )),
        (status = 304, description = "If-None-Match names the current picture",
            headers(("ETag" = String), ("Cache-Control" = String))),
        (status = 401, body = Problem, content_type = "application/problem+json",
            headers(("WWW-Authenticate" = String, description = "Bearer error=\"invalid_token\""))),
        (status = 404, body = Problem, content_type = "application/problem+json",
            description = "avatar_not_found: no picture, a malformed id, or a user who is disabled or not in the organisation",
            headers(("Cache-Control" = String, description = "private, max-age=86400"))),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "rate_limited: more than 600 pictures a minute for the user on this replica",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry"))),
        (status = 500, body = Problem, content_type = "application/problem+json",
            description = "internal: the server failed to process the request"),
        (status = 503, body = Problem, content_type = "application/problem+json",
            description = "unavailable: the store is temporarily unavailable",
            headers(("Retry-After" = String, description = "Seconds after which the client may retry")))
    )
)]
pub fn avatar() {}
