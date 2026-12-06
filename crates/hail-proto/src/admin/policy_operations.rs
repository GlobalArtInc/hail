use crate::admin::{
    AdminAuthMethod, AdminAuthMethodList, AuthMethodOrderRequest, PolicyLayer, PolicyLayerInput,
    UpdateAuthMethodRequest,
};
use crate::problem::Problem;

#[utoipa::path(
    get,
    path = "/api/v1/admin/policies/org",
    security(("console" = [])),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the organisation layer"))),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_org_policy() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/policies/groups/{id}",
    params(("id" = String, Path)),
    security(("console" = [])),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the group layer"))),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_group_policy() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/policies/users/{id}",
    params(("id" = String, Path)),
    security(("console" = [])),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the user layer"))),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_user_policy() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/policies/org",
    params(
        ("If-Match" = String, Header, description = "ETag of the layer the change is based on"),
        ("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")
    ),
    security(("console" = [])),
    request_body(content = PolicyLayerInput, content_type = "application/json"),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the saved layer"))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn put_org_policy() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/policies/groups/{id}",
    params(
        ("id" = String, Path),
        ("If-Match" = String, Header, description = "ETag of the layer the change is based on"),
        ("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")
    ),
    security(("console" = [])),
    request_body(content = PolicyLayerInput, content_type = "application/json"),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the saved layer"))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn put_group_policy() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/policies/users/{id}",
    params(
        ("id" = String, Path),
        ("If-Match" = String, Header, description = "ETag of the layer the change is based on"),
        ("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")
    ),
    security(("console" = [])),
    request_body(content = PolicyLayerInput, content_type = "application/json"),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the saved layer"))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn put_user_policy() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/policies/org/preview",
    params(("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")),
    security(("console" = [])),
    request_body(content = PolicyLayerInput, content_type = "application/json"),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            description = "The layer as it would be saved; nothing is saved"),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn preview_org_policy() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/policies/groups/{id}/preview",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")
    ),
    security(("console" = [])),
    request_body(content = PolicyLayerInput, content_type = "application/json"),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            description = "The layer as it would be saved; nothing is saved"),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn preview_group_policy() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/policies/users/{id}/preview",
    params(
        ("id" = String, Path),
        ("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")
    ),
    security(("console" = [])),
    request_body(content = PolicyLayerInput, content_type = "application/json"),
    responses(
        (status = 200, body = PolicyLayer, content_type = "application/json",
            description = "The layer as it would be saved; nothing is saved"),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn preview_user_policy() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/auth-methods",
    security(("console" = [])),
    responses(
        (status = 200, body = AdminAuthMethodList, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn list_auth_methods() {}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/auth-methods/{id}",
    params(
        ("id" = String, Path),
        ("If-Match" = String, Header, description = "ETag of the method the change is based on"),
        ("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")
    ),
    security(("console" = [])),
    request_body(content = UpdateAuthMethodRequest, content_type = "application/json"),
    responses(
        (status = 200, body = AdminAuthMethod, content_type = "application/json",
            headers(("ETag" = String, description = "Version of the saved method"))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "last_auth_method: the last enabled method cannot be disabled; \
                console_sign_in_method: the console signs in through local"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn update_auth_method() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/auth-methods/order",
    params(("X-CSRF-Token" = String, Header, description = "Token from GET /api/v1/admin/session")),
    security(("console" = [])),
    request_body(content = AuthMethodOrderRequest, content_type = "application/json"),
    responses(
        (status = 200, body = AdminAuthMethodList, content_type = "application/json"),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn order_auth_methods() {}
