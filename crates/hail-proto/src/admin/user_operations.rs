use super::{User, UserAccountOrderRequest, UserDetail};
use crate::problem::Problem;

#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{id}/account-order",
    security(("console" = [])),
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header, description = "The user's ETag")
    ),
    request_body(content = UserAccountOrderRequest, content_type = "application/json"),
    responses(
        (status = 200, body = UserDetail, content_type = "application/json", headers(("ETag" = String))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "conflict: the assignments differ from the accounts the user receives"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn set_account_order() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{id}/roles/admin",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = User, content_type = "application/json", headers(("ETag" = String)),
            description = "The user holds the role; a repeat changes nothing"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn grant_admin_role() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/users/{id}/roles/admin",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = User, content_type = "application/json", headers(("ETag" = String)),
            description = "The user does not hold the role; their console sessions ended"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "cannot_revoke_self or last_admin")
    )
)]
pub fn revoke_admin_role() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}/avatar",
    security(("console" = [])),
    params(
        ("id" = String, Path),
        ("v" = Option<String>, Query, description = "The user's avatar token"),
        ("If-None-Match" = Option<String>, Header)
    ),
    responses(
        (status = 200, description = "A 256 x 256 JPEG", content(("image/jpeg")),
            headers(("ETag" = String), ("Cache-Control" = String),
                ("X-Content-Type-Options" = String), ("Content-Security-Policy" = String))),
        (status = 304, description = "If-None-Match names the current picture",
            headers(("ETag" = String), ("Cache-Control" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json",
            description = "not_found for a malformed id; avatar_not_found when the user has no uploaded picture; Gravatar pictures are never served here")
    )
)]
pub fn get_avatar() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{id}/avatar",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    request_body(description = "The picture, at most 2 MiB; its content must match the content type",
        content(("image/png"), ("image/jpeg"), ("image/webp"))),
    responses(
        (status = 200, body = UserDetail, content_type = "application/json", headers(("ETag" = String)),
            description = "The user with the new avatar token; the same picture again changes nothing"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 413, body = Problem, content_type = "application/problem+json",
            description = "avatar_too_large"),
        (status = 415, body = Problem, content_type = "application/problem+json",
            description = "avatar_unsupported_format"),
        (status = 422, body = Problem, content_type = "application/problem+json",
            description = "avatar_dimensions or avatar_invalid"),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "rate_limited: more than 30 pictures a minute from the administrator",
            headers(("Retry-After" = String))),
        (status = 503, body = Problem, content_type = "application/problem+json",
            description = "avatar_busy or service_unavailable",
            headers(("Retry-After" = String)))
    )
)]
pub fn set_avatar() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/users/{id}/avatar",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = UserDetail, content_type = "application/json", headers(("ETag" = String)),
            description = "The user without an avatar token; also when there was no picture"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn clear_avatar() {}
