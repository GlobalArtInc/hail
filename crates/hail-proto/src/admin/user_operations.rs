use super::{UserAccountOrderRequest, UserDetail};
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
