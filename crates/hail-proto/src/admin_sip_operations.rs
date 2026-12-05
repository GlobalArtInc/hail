use crate::admin_sip::{
    AdminSipAccount, AdminSipServer, Assignment, CreateAssignmentRequest, CreateSipAccountRequest,
    PageQuery, SipAccountListQuery, SipAccountPage, SipServerFields, SipServerPage,
    UpdateAssignmentRequest, UpdateSipAccountRequest,
};
use crate::problem::Problem;

#[utoipa::path(
    get,
    path = "/api/v1/admin/sip-servers",
    params(PageQuery),
    security(("console" = [])),
    responses(
        (status = 200, body = SipServerPage, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json",
            description = "validation_failed: cursor or limit")
    )
)]
pub fn list_sip_servers() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/sip-servers",
    params(
        ("X-CSRF-Token" = String, Header),
        ("Idempotency-Key" = Option<String>, Header, description = "A UUID per logical submission")
    ),
    security(("console" = [])),
    request_body(content = SipServerFields, content_type = "application/json"),
    responses(
        (status = 201, body = AdminSipServer, content_type = "application/json",
            headers(("ETag" = String), ("Idempotency-Replayed" = Option<String>))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "idempotency_conflict"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn create_sip_server() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/sip-servers/{id}",
    params(("id" = String, Path)),
    security(("console" = [])),
    responses(
        (status = 200, body = AdminSipServer, content_type = "application/json",
            headers(("ETag" = String))),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_sip_server() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/sip-servers/{id}",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header)
    ),
    security(("console" = [])),
    request_body(content = SipServerFields, content_type = "application/json"),
    responses(
        (status = 200, body = AdminSipServer, content_type = "application/json",
            headers(("ETag" = String))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "conflict: the new domain makes two account addresses equal"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn update_sip_server() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/sip-servers/{id}",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header)
    ),
    security(("console" = [])),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "sip_server_in_use"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn delete_sip_server() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/sip-accounts",
    params(SipAccountListQuery),
    security(("console" = [])),
    responses(
        (status = 200, body = SipAccountPage, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json",
            description = "validation_failed: cursor, limit, sip_server_id or unassigned")
    )
)]
pub fn list_sip_accounts() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/sip-accounts",
    params(
        ("X-CSRF-Token" = String, Header),
        ("Idempotency-Key" = Option<String>, Header, description = "A UUID per logical submission")
    ),
    security(("console" = [])),
    request_body(content = CreateSipAccountRequest, content_type = "application/json"),
    responses(
        (status = 201, body = AdminSipAccount, content_type = "application/json",
            headers(("ETag" = String), ("Idempotency-Replayed" = Option<String>))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "conflict with errors on user, or idempotency_conflict"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 503, body = Problem, content_type = "application/problem+json",
            headers(("Retry-After" = String)))
    )
)]
pub fn create_sip_account() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/sip-accounts/{id}",
    params(("id" = String, Path)),
    security(("console" = [])),
    responses(
        (status = 200, body = AdminSipAccount, content_type = "application/json",
            headers(("ETag" = String))),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_sip_account() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/sip-accounts/{id}",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header)
    ),
    security(("console" = [])),
    request_body(content = UpdateSipAccountRequest, content_type = "application/json"),
    responses(
        (status = 200, body = AdminSipAccount, content_type = "application/json",
            headers(("ETag" = String))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "conflict with errors on user"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json"),
        (status = 503, body = Problem, content_type = "application/problem+json",
            headers(("Retry-After" = String)))
    )
)]
pub fn update_sip_account() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/sip-accounts/{id}",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header)
    ),
    security(("console" = [])),
    responses(
        (status = 204, description = "Deleted with its assignments and its stored password"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn delete_sip_account() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/sip-accounts/{id}/assignments",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header, description = "The account's ETag"),
        ("Idempotency-Key" = Option<String>, Header, description = "A UUID per logical submission")
    ),
    security(("console" = [])),
    request_body(content = CreateAssignmentRequest, content_type = "application/json"),
    responses(
        (status = 201, body = Assignment, content_type = "application/json",
            headers(("ETag" = String), ("Idempotency-Replayed" = Option<String>))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "assignment_exists or idempotency_conflict"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn create_assignment() {}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/assignments/{id}",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header)
    ),
    security(("console" = [])),
    request_body(content = UpdateAssignmentRequest, content_type = "application/json"),
    responses(
        (status = 200, body = Assignment, content_type = "application/json",
            headers(("ETag" = String))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn update_assignment() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/assignments/{id}",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header),
        ("If-Match" = String, Header)
    ),
    security(("console" = [])),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn delete_assignment() {}
