use super::sip_check::{SipServerCheck, SipServerCheckRequest};
use crate::problem::Problem;

#[utoipa::path(
    post,
    path = "/api/v1/admin/sip-servers/check",
    params(("X-CSRF-Token" = String, Header)),
    security(("console" = [])),
    request_body(content = SipServerCheckRequest, content_type = "application/json"),
    responses(
        (status = 200, body = SipServerCheck, content_type = "application/json"),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "rate_limited: checks per minute or checks running at once",
            headers(("Retry-After" = String)))
    )
)]
pub fn check_sip_server_settings() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/sip-servers/{id}/check",
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    security(("console" = [])),
    responses(
        (status = 200, body = SipServerCheck, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json",
            description = "rate_limited: checks per minute or checks running at once",
            headers(("Retry-After" = String)))
    )
)]
pub fn check_sip_server() {}
