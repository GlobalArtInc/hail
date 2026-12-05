use std::collections::HashMap;

use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::Response;
use hail_proto::admin::{
    self, AccountRef, AssignmentVia, GroupRef, UpdateUserRequest, UserAccountEntry, UserDetail,
    UserPage,
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{actor, failure_key, respond, signin_of, store_failed};
use super::cursor::{self, CursorKind};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, DEFAULT_LIMIT, Query, Rejection, reject};
use super::validate::{self, Errors};
use super::views::{self, Lockout};
use crate::passwords;
use crate::signin::{FailureKey, SigninService};
use crate::store::admin_users::{self, AdminUser, UserFilter};
use crate::store::audit_query::{self, AuditFilter};
use crate::store::users::{self, UserChanges, UserStatus};
use crate::store::{OrgScope, StoreError, admin_devices};

pub(super) const EMAIL_KEY: &str = "app_user_org_email_key";
const ACTIVITY: i64 = 3;

#[derive(Clone, Copy)]
enum StatusFilter {
    Active,
    Disabled,
    Locked,
}

pub(super) async fn lockouts(
    state: &AdminState,
    connection: &mut PgConnection,
    signin: &SigninService,
    key: &FailureKey,
    scope: &OrgScope,
    found: &[AdminUser],
) -> Result<HashMap<Uuid, Lockout>, StoreError> {
    let keys: Vec<_> = found
        .iter()
        .map(|user| key.name(scope, &passwords::normalize_username(&user.email)))
        .collect();
    let counters: HashMap<_, _> = admin_users::counters(&mut *connection, scope, &keys)
        .await?
        .into_iter()
        .collect();
    let now = state.tokens.now();
    let window = signin.settings().lockout.window;
    Ok(found
        .iter()
        .zip(keys.iter())
        .map(|(user, key)| (user.id, Lockout::of(counters.get(key), now, window)))
        .collect())
}

pub(super) async fn representation(
    state: &AdminState,
    connection: &mut PgConnection,
    signin: &SigninService,
    key: &FailureKey,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<(AdminUser, admin::User)>, StoreError> {
    let Some(user) = admin_users::find(&mut *connection, scope, id).await? else {
        return Ok(None);
    };
    let groups = admin_users::groups_of(&mut *connection, scope, &[id]).await?;
    let lockout = lockouts(
        state,
        connection,
        signin,
        key,
        scope,
        std::slice::from_ref(&user),
    )
    .await?
    .remove(&id)
    .unwrap_or_default();
    let view = views::user(&user, &groups, lockout);
    Ok(Some((user, view)))
}

async fn locked_users(
    state: &AdminState,
    connection: &mut PgConnection,
    key: &FailureKey,
    scope: &OrgScope,
) -> Result<Vec<Uuid>, StoreError> {
    let locked = admin_users::locked_counters(&mut *connection, scope, state.tokens.now()).await?;
    if locked.is_empty() {
        return Ok(Vec::new());
    }
    Ok(admin_users::emails(&mut *connection, scope)
        .await?
        .into_iter()
        .filter(|(_, email)| {
            locked.contains(&key.name(scope, &passwords::normalize_username(email)))
        })
        .map(|(id, _)| id)
        .collect())
}

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    uri: Uri,
) -> Response {
    respond(list_users(&state, request_id, &context, &uri).await)
}

async fn list_users(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    uri: &Uri,
) -> Result<Response, Rejection> {
    let query = Query::parse(
        uri.query(),
        &["q", "status", "group_id", "cursor", "limit"],
        request_id,
    )?;
    let q = query.text("q", request_id)?;
    let status = query.one_of(
        "status",
        &[
            ("active", StatusFilter::Active),
            ("disabled", StatusFilter::Disabled),
            ("locked", StatusFilter::Locked),
        ],
        request_id,
    )?;
    let group_id = query.uuid("group_id", request_id)?;
    let limit = query.limit(DEFAULT_LIMIT, request_id)?;
    let after = cursor::read_name_cursor(&query, CursorKind::Users, request_id)?;
    let signin = signin_of(state, request_id)?;
    let scope = &context.scope;
    let key = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut connection = state
        .tokens
        .pool()
        .acquire()
        .await
        .map_err(|error| failed(error.into()))?;
    let mut filter = UserFilter {
        q,
        group_id,
        ..UserFilter::default()
    };
    match status {
        None => {}
        Some(StatusFilter::Disabled) => filter.status = Some(UserStatus::Disabled),
        Some(StatusFilter::Active) => {
            filter.status = Some(UserStatus::Active);
            filter.except = Some(
                locked_users(state, &mut connection, &key, scope)
                    .await
                    .map_err(failed)?,
            );
        }
        Some(StatusFilter::Locked) => {
            filter.status = Some(UserStatus::Active);
            filter.only = Some(
                locked_users(state, &mut connection, &key, scope)
                    .await
                    .map_err(failed)?,
            );
        }
    }
    let mut rows = admin_users::list(
        &mut *connection,
        scope,
        &filter,
        after.as_ref(),
        i64::from(limit) + 1,
    )
    .await
    .map_err(failed)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let total = admin_users::count(&mut *connection, scope, &filter)
        .await
        .map_err(failed)?;
    let ids: Vec<Uuid> = rows.iter().map(|user| user.id).collect();
    let groups = admin_users::groups_of(&mut *connection, scope, &ids)
        .await
        .map_err(failed)?;
    let locks = lockouts(state, &mut connection, signin, &key, scope, &rows)
        .await
        .map_err(failed)?;
    let next_cursor = rows
        .last()
        .filter(|_| more)
        .and_then(|last| cursor::name_cursor(CursorKind::Users, &last.sort_key(), last.id));
    let page = UserPage {
        items: rows
            .iter()
            .map(|user| {
                views::user(
                    user,
                    &groups,
                    locks.get(&user.id).copied().unwrap_or_default(),
                )
            })
            .collect(),
        next_cursor,
        total: u64::try_from(total).ok(),
    };
    Ok(request::json(StatusCode::OK, &page, None, request_id))
}

fn account_entries(rows: Vec<admin_users::AccountEntry>) -> Vec<UserAccountEntry> {
    let mut entries: Vec<(Uuid, UserAccountEntry)> = Vec::new();
    for row in rows {
        let direct = row.group.is_none();
        let existing = entries
            .iter()
            .position(|(account, _)| *account == row.account_id);
        if existing.is_some() && !direct {
            continue;
        }
        let entry = UserAccountEntry {
            assignment_id: row.assignment_id.to_string(),
            position: row.position,
            account: AccountRef {
                id: row.account_id.to_string(),
                label: row.label.clone().unwrap_or_else(|| row.aor.clone()),
                aor: row.aor.clone(),
            },
            via: match row.group {
                Some((id, name)) => AssignmentVia::Group {
                    group: GroupRef {
                        id: id.to_string(),
                        name,
                    },
                },
                None => AssignmentVia::User,
            },
        };
        match existing {
            Some(index) => entries[index] = (row.account_id, entry),
            None => entries.push((row.account_id, entry)),
        }
    }
    let mut entries: Vec<UserAccountEntry> = entries.into_iter().map(|(_, entry)| entry).collect();
    entries.sort_by_key(|entry| entry.position);
    entries
}

pub async fn show(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
) -> Response {
    respond(show_user(&state, request_id, &context, &id).await)
}

async fn show_user(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let signin = signin_of(state, request_id)?;
    let scope = &context.scope;
    let key = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut connection = state
        .tokens
        .pool()
        .acquire()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some((_, user)) = representation(state, &mut connection, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    let accounts = admin_users::accounts(&mut *connection, scope, id)
        .await
        .map_err(failed)?;
    let devices = admin_devices::of_user(&mut *connection, scope, id)
        .await
        .map_err(failed)?;
    let activity = audit_query::page(
        &mut *connection,
        scope,
        &AuditFilter {
            actor: Some(audit_log::user_target(id)),
            ..AuditFilter::default()
        },
        None,
        ACTIVITY,
    )
    .await
    .map_err(failed)?;
    let etag = user.etag.clone();
    let detail = UserDetail {
        user,
        accounts: account_entries(accounts),
        devices: devices.iter().map(views::device).collect(),
        activity: activity.iter().map(views::audit_entry).collect(),
    };
    Ok(request::json(
        StatusCode::OK,
        &detail,
        Some(&etag),
        request_id,
    ))
}

pub async fn update(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(update_user(&state, request_id, &context, &id, request).await)
}

struct Edit {
    email: Option<String>,
    display_name: Option<String>,
    extension: Option<Option<String>>,
    must_change_password: Option<bool>,
}

fn edit(input: UpdateUserRequest, request_id: RequestId) -> Result<Edit, Rejection> {
    let mut errors = Errors::new();
    let email = input
        .email
        .and_then(|value| errors.take(validate::email(&value)));
    let display_name = input
        .display_name
        .and_then(|value| errors.take(validate::display_name(&value)));
    let extension = input
        .attributes
        .and_then(|value| errors.take(validate::extension(&value)));
    errors
        .finish()
        .map_err(|errors| reject(Problem::invalid(errors), request_id))?;
    Ok(Edit {
        email,
        display_name,
        extension,
        must_change_password: input.must_change_password,
    })
}

async fn update_user(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, body) = request.into_parts();
    let signin = signin_of(state, request_id)?;
    let body =
        request::read_json::<UpdateUserRequest>(state, request_id, &parts.headers, body).await?;
    let actor = actor(state, context, &parts);
    let edit = edit(body.value, request_id)?;
    let scope = &context.scope;
    let key = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let password = admin_users::lock_password(&mut tx, scope, id)
        .await
        .map_err(failed)?;
    let Some(current) = admin_users::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    request::require_match(
        &parts.headers,
        &request::etag("user", id, current.version),
        request_id,
    )?;
    let before_extension = views::attributes(&current.attributes).extension;
    let after_extension = match &edit.extension {
        Some(extension) => extension.clone(),
        None => before_extension.clone(),
    };
    let changes = UserChanges {
        email: edit.email.clone().unwrap_or_else(|| current.email.clone()),
        display_name: edit
            .display_name
            .clone()
            .or_else(|| current.display_name.clone()),
        attributes: validate::with_extension(&current.attributes, after_extension.as_deref()),
        must_change_password: edit
            .must_change_password
            .unwrap_or(current.must_change_password),
    };
    match users::update(&mut *tx, scope, id, &changes).await {
        Ok(_) => {}
        Err(StoreError::Conflict { constraint }) if constraint == EMAIL_KEY => {
            return Err(reject(
                Problem::taken("email_taken", "email", "The e-mail address is already used"),
                request_id,
            ));
        }
        Err(error) => return Err(failed(error)),
    }
    if let (Some(must_change), Some(_)) = (edit.must_change_password, password) {
        admin_users::set_password_must_change(&mut tx, scope, id, must_change)
            .await
            .map_err(failed)?;
    }
    let change = Change::new(audit_log::USER_UPDATED, audit_log::user_target(id))
        .param(
            "user",
            changes
                .display_name
                .clone()
                .unwrap_or_else(|| changes.email.clone()),
        )
        .field(
            "display_name",
            json!(current.display_name),
            json!(changes.display_name),
        )
        .field("email", json!(current.email), json!(changes.email))
        .field("extension", json!(before_extension), json!(after_extension))
        .field(
            "must_change_password",
            json!(current.must_change_password),
            json!(changes.must_change_password),
        );
    if !change.diff.is_empty() {
        audit_log::record(&mut tx, scope, &actor, change)
            .await
            .map_err(failed)?;
    }
    let Some((_, user)) = representation(state, &mut tx, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(failed(StoreError::NotFound));
    };
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = user.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &user,
        Some(&etag),
        request_id,
    ))
}
