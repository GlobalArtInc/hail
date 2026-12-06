use axum::extract::rejection::PathRejection;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::admin::{
    AdminSipAccount, Assignee, Assignment, PasswordState, SipAccountPage, SipServerRef,
};
use hail_proto::problem::FieldErrorCode;
use hail_proto::profile::CredentialMode;
use hail_proto::{Secret, Timestamp};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::AdminState;
use super::fields::Fields;
use super::guard::AdminContext;
use super::page::{self, Cursor, Filters, like_pattern};
use super::problem::{Problem, RequestId};
use super::sip_rules::{MAX_NAME_CHARS, MAX_PASSWORD_BYTES, MAX_USER_CHARS, is_user_part, user_of};
use super::sip_server_fields::stage_one_mode;
use super::wire::{etag, json_response, parse_id, path_id};
use crate::store::sip_admin_accounts::{self, AccountFilter, AdminAccountRow};
use crate::store::sip_admin_assignments::{self, AssigneeView, AssignmentView};
use crate::store::{OrgScope, StoreError};

pub const KIND: &str = "sip_account";
pub const ASSIGNMENT_KIND: &str = "assignment";

#[derive(Debug)]
pub struct AccountInput {
    pub sip_server_id: Uuid,
    pub user: String,
    pub auth_user: String,
    pub display_name: String,
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    pub password: Option<Secret>,
}

pub fn parse_account(
    map: Map<String, Value>,
    password_required: bool,
) -> Result<AccountInput, Problem<'static>> {
    let mut f = Fields::new(map);
    let server = f.text("sip_server_id", 64);
    let sip_server_id = server.and_then(|text| {
        let id = parse_id(&text);
        if id.is_none() {
            f.fail("sip_server_id", FieldErrorCode::Invalid);
        }
        id
    });
    let user = f.text("user", MAX_USER_CHARS).and_then(|user| {
        if is_user_part(&user) {
            Some(user)
        } else {
            f.fail("user", FieldErrorCode::Invalid);
            None
        }
    });
    let auth_user = f.text("auth_user", MAX_NAME_CHARS);
    let display_name = f.text("display_name", MAX_NAME_CHARS);
    let call_display = f.nullable_text("call_display", MAX_NAME_CHARS);
    let mode = f.choice("credential_mode");
    let credential_mode = stage_one_mode(&mut f, mode);
    let password = f.secret("password", MAX_PASSWORD_BYTES, password_required);
    let value = (|| {
        Some(AccountInput {
            sip_server_id: sip_server_id?,
            user: user?,
            auth_user: auth_user?,
            display_name: display_name?,
            call_display: call_display?,
            credential_mode: credential_mode?,
            password: password?,
        })
    })();
    f.finish(value)
}

pub fn account_etag(id: Uuid, revision: i64) -> String {
    etag(KIND, id, revision)
}

pub fn assignment_view(view: &AssignmentView) -> Assignment {
    let assignee = match &view.assignee {
        AssigneeView::User { id, name } => Assignee::User {
            id: id.to_string(),
            name: name.clone(),
        },
        AssigneeView::Group { id, name, members } => Assignee::Group {
            id: id.to_string(),
            name: name.clone(),
            member_count: u64::try_from(*members).unwrap_or_default(),
        },
    };
    Assignment {
        id: view.id.to_string(),
        assignee,
        position: u32::try_from(view.position).unwrap_or_default(),
        etag: etag(ASSIGNMENT_KIND, view.id, view.revision),
    }
}

fn account_view(row: &AdminAccountRow, assignments: &[AssignmentView]) -> AdminSipAccount {
    let user = user_of(&row.aor).to_owned();
    AdminSipAccount {
        id: row.id.to_string(),
        sip_server: SipServerRef {
            id: row.sip_server_id.to_string(),
            label: row
                .server_label
                .clone()
                .unwrap_or_else(|| row.server_domain.clone()),
            domain: row.server_domain.clone(),
        },
        auth_user: row.auth_user.clone().unwrap_or_else(|| user.clone()),
        display_name: row.display_name.clone().unwrap_or_else(|| user.clone()),
        user,
        aor: row.aor.clone(),
        call_display: row.call_display.clone(),
        credential_mode: row.credential_mode,
        password: PasswordState {
            set: row.has_secret,
            changed_at: row.password_changed_at.map(Timestamp::new),
        },
        assignments: assignments
            .iter()
            .filter(|view| view.account_id == row.id)
            .map(assignment_view)
            .collect(),
        created_at: Timestamp::new(row.created_at),
        updated_at: Timestamp::new(row.updated_at),
        etag: account_etag(row.id, row.revision),
    }
}

pub async fn load(
    tx: &mut sqlx::PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<AdminSipAccount>, StoreError> {
    let Some(row) = sip_admin_accounts::find(&mut *tx, scope, id).await? else {
        return Ok(None);
    };
    let views = sip_admin_assignments::views_for_accounts(&mut *tx, scope, &[id]).await?;
    Ok(Some(account_view(&row, &views)))
}

pub fn audit_view(account: &AdminSipAccount) -> Map<String, Value> {
    let view = json!({
        "sip_server_id": account.sip_server.id,
        "user": account.user,
        "auth_user": account.auth_user,
        "display_name": account.display_name,
        "call_display": account.call_display,
        "credential_mode": account.credential_mode,
    });
    match view {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

pub fn target(id: Uuid) -> String {
    format!("{KIND}:{id}")
}

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    RawQuery(query): RawQuery,
) -> Response {
    let query = match page::parse(query.as_deref(), Filters::Accounts) {
        Ok(query) => query,
        Err(problem) => return problem.respond(request_id),
    };
    let filter = AccountFilter {
        pattern: query.q.as_deref().map(like_pattern),
        sip_server_id: query.sip_server_id,
        unassigned: query.unassigned,
    };
    let after = query
        .after
        .as_ref()
        .map(|cursor| (cursor.key.as_str(), cursor.id));
    let pool = state.tokens.pool();
    let scope = &context.scope;
    let listed = async {
        let rows = sip_admin_accounts::page(pool, scope, &filter, after, query.limit + 1).await?;
        let total = sip_admin_accounts::count(pool, scope, &filter).await?;
        Ok::<_, StoreError>((rows, total))
    };
    let (mut rows, total) = match listed.await {
        Ok(listed) => listed,
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot list SIP accounts");
            return Problem::store(&error).respond(request_id);
        }
    };
    let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
    let next_cursor = (rows.len() > limit).then(|| {
        rows.truncate(limit);
        rows.last().map(|row| {
            Cursor {
                key: row.sort_key.clone(),
                id: row.id,
            }
            .encode()
        })
    });
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let views = match sip_admin_assignments::views_for_accounts(pool, scope, &ids).await {
        Ok(views) => views,
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot list assignments");
            return Problem::store(&error).respond(request_id);
        }
    };
    let body = SipAccountPage {
        items: rows.iter().map(|row| account_view(row, &views)).collect(),
        next_cursor: next_cursor.flatten(),
        total: Some(u64::try_from(total).unwrap_or_default()),
    };
    json_response(StatusCode::OK, &body, None, request_id)
}

pub async fn show(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let Some(id) = path_id(path) else {
        return Problem::not_found().respond(request_id);
    };
    let found = async {
        let mut connection = state.tokens.pool().acquire().await?;
        load(&mut connection, &context.scope, id).await
    };
    match found.await {
        Ok(Some(body)) => json_response(StatusCode::OK, &body, Some(&body.etag), request_id),
        Ok(None) => Problem::not_found().respond(request_id),
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot read a SIP account");
            Problem::store(&error).respond(request_id)
        }
    }
}
