use super::{
    AdminDevice, AdminSession, AuditPage, CreateGroupRequest, CreateUserRequest,
    CreateUserResponse, DevicePage, Group, GroupPage, MemberPage, ResetPasswordRequest,
    ResetPasswordResponse, UpdateGroupRequest, UpdateUserRequest, User, UserDetail, UserPage,
};
use crate::problem::Problem;

#[utoipa::path(
    get,
    path = "/api/v1/admin/session",
    security(("console" = [])),
    responses(
        (status = 200, body = AdminSession, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json",
            description = "unauthenticated, with sign_in_url"),
        (status = 403, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn session() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/session/sign-out",
    security(("console" = [])),
    params(("X-CSRF-Token" = String, Header)),
    responses(
        (status = 204, description = "The console session ended and the cookie is cleared"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn sign_out() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    security(("console" = [])),
    params(
        ("q" = Option<String>, Query, description = "Substring of the display name or e-mail"),
        ("status" = Option<String>, Query, description = "active, disabled or locked"),
        ("group_id" = Option<String>, Query),
        ("cursor" = Option<String>, Query),
        ("limit" = Option<u32>, Query, description = "1 to 100, default 25")
    ),
    responses(
        (status = 200, body = UserPage, content_type = "application/json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn list_users() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users",
    security(("console" = [])),
    params(
        ("X-CSRF-Token" = String, Header),
        ("Idempotency-Key" = Option<String>, Header, description = "UUID; the same key and body replay the stored response")
    ),
    request_body(content = CreateUserRequest, content_type = "application/json"),
    responses(
        (status = 201, body = CreateUserResponse, content_type = "application/json",
            headers(("ETag" = String), ("Idempotency-Replayed" = Option<String>))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "email_taken or idempotency_conflict"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn create_user() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}",
    security(("console" = [])),
    params(("id" = String, Path)),
    responses(
        (status = 200, body = UserDetail, content_type = "application/json", headers(("ETag" = String))),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_user() {}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/users/{id}",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header), ("If-Match" = String, Header)),
    request_body(content = UpdateUserRequest, content_type = "application/json"),
    responses(
        (status = 200, body = User, content_type = "application/json", headers(("ETag" = String))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json", description = "email_taken"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn update_user() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/disable",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = User, content_type = "application/json", headers(("ETag" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "cannot_disable_self or last_admin")
    )
)]
pub fn disable_user() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/enable",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = User, content_type = "application/json", headers(("ETag" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn enable_user() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/unlock",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = User, content_type = "application/json", headers(("ETag" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn unlock_user() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/reset-password",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    request_body(content = ResetPasswordRequest, content_type = "application/json"),
    responses(
        (status = 200, body = ResetPasswordResponse, content_type = "application/json", headers(("ETag" = String))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn reset_password() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/groups",
    security(("console" = [])),
    params(
        ("q" = Option<String>, Query, description = "Substring of the name"),
        ("cursor" = Option<String>, Query),
        ("limit" = Option<u32>, Query, description = "1 to 100, default 25")
    ),
    responses(
        (status = 200, body = GroupPage, content_type = "application/json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn list_groups() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/groups",
    security(("console" = [])),
    params(("X-CSRF-Token" = String, Header), ("Idempotency-Key" = Option<String>, Header)),
    request_body(content = CreateGroupRequest, content_type = "application/json"),
    responses(
        (status = 201, body = Group, content_type = "application/json",
            headers(("ETag" = String), ("Idempotency-Replayed" = Option<String>))),
        (status = 400, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json",
            description = "group_name_taken or idempotency_conflict"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn create_group() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/groups/{id}",
    security(("console" = [])),
    params(("id" = String, Path)),
    responses(
        (status = 200, body = Group, content_type = "application/json", headers(("ETag" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn get_group() {}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/groups/{id}",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header), ("If-Match" = String, Header)),
    request_body(content = UpdateGroupRequest, content_type = "application/json"),
    responses(
        (status = 200, body = Group, content_type = "application/json", headers(("ETag" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json", description = "group_name_taken"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn update_group() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/groups/{id}",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header), ("If-Match" = String, Header)),
    responses(
        (status = 204, description = "The group, its memberships, assignments and policy layer are gone"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 412, body = Problem, content_type = "application/problem+json"),
        (status = 428, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn delete_group() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/groups/{id}/members",
    security(("console" = [])),
    params(
        ("id" = String, Path),
        ("q" = Option<String>, Query, description = "Substring of the display name or e-mail"),
        ("cursor" = Option<String>, Query),
        ("limit" = Option<u32>, Query, description = "1 to 100, default 25")
    ),
    responses(
        (status = 200, body = MemberPage, content_type = "application/json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn list_members() {}

#[utoipa::path(
    put,
    path = "/api/v1/admin/groups/{id}/members/{user_id}",
    security(("console" = [])),
    params(("id" = String, Path), ("user_id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 204, description = "The user is a member"),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn add_member() {}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/groups/{id}/members/{user_id}",
    security(("console" = [])),
    params(("id" = String, Path), ("user_id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 204, description = "The user is not a member"),
        (status = 404, body = Problem, content_type = "application/problem+json", description = "Unknown group")
    )
)]
pub fn remove_member() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/devices",
    security(("console" = [])),
    params(
        ("q" = Option<String>, Query, description = "Substring of the user's name or e-mail or the model"),
        ("status" = Option<String>, Query, description = "active or revoked"),
        ("platform" = Option<String>, Query),
        ("user_id" = Option<String>, Query),
        ("cursor" = Option<String>, Query),
        ("limit" = Option<u32>, Query, description = "1 to 100, default 25")
    ),
    responses(
        (status = 200, body = DevicePage, content_type = "application/json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn list_devices() {}

#[utoipa::path(
    post,
    path = "/api/v1/admin/devices/{id}/revoke",
    security(("console" = [])),
    params(("id" = String, Path), ("X-CSRF-Token" = String, Header)),
    responses(
        (status = 200, body = AdminDevice, content_type = "application/json", headers(("ETag" = String))),
        (status = 404, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn revoke_device() {}

#[utoipa::path(
    get,
    path = "/api/v1/admin/audit",
    security(("console" = [])),
    params(
        ("period" = Option<String>, Query, description = "24h, 7d or 30d; wins over from and to"),
        ("from" = Option<String>, Query, description = "RFC 3339"),
        ("to" = Option<String>, Query, description = "RFC 3339"),
        ("q" = Option<String>, Query, description = "Substring of the actor name, target or action"),
        ("category" = Option<String>, Query, description = "sign_in, devices, credentials, admin or server"),
        ("result" = Option<String>, Query, description = "ok or fail"),
        ("cursor" = Option<String>, Query),
        ("limit" = Option<u32>, Query, description = "1 to 100, default 50")
    ),
    responses(
        (status = 200, body = AuditPage, content_type = "application/json"),
        (status = 422, body = Problem, content_type = "application/problem+json")
    )
)]
pub fn audit() {}
