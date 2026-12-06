use std::time::Duration as StdDuration;

use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::Response;
use hail_proto::Timestamp;
use hail_proto::admin::{AuditCategory, AuditPage, AuditResult, FieldErrorCode};
use time::{Duration, OffsetDateTime};

use super::AdminState;
use super::common::{respond, store_failed};
use super::cursor::{self, CursorKind};
use super::guard::AdminContext;
use super::idempotency::KEEP_FOR;
use super::problem::{Problem, RequestId};
use super::request::{self, Query, Rejection, reject};
use super::views;
use crate::store::audit_query::{self, AuditFilter, PURGE_BATCH};
use crate::store::{StoreError, idempotency};
use crate::tokens::TokenService;

pub const DEFAULT_AUDIT_LIMIT: u32 = 50;
pub const CLEANUP_INTERVAL: StdDuration = StdDuration::from_secs(3600);
const MAX_PURGE_BATCHES: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminCleanup {
    pub audit_events: u64,
    pub idempotency_records: u64,
}

pub async fn clean_up(
    tokens: &TokenService,
    retention: StdDuration,
) -> Result<AdminCleanup, StoreError> {
    let scope = match tokens.scope().await {
        Ok(scope) => scope,
        Err(StoreError::NoOrganisation) => {
            return Ok(AdminCleanup {
                audit_events: 0,
                idempotency_records: 0,
            });
        }
        Err(error) => return Err(error),
    };
    let now = tokens.now();
    let retention = Duration::try_from(retention).unwrap_or(Duration::MAX);
    let before = now
        .checked_sub(retention)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let mut audit_events = 0;
    for _ in 0..MAX_PURGE_BATCHES {
        let deleted = audit_query::purge_before(tokens.pool(), &scope, before).await?;
        audit_events += deleted;
        if deleted < PURGE_BATCH as u64 {
            break;
        }
    }
    let idempotency_records =
        idempotency::purge_before(tokens.pool(), &scope, now - KEEP_FOR).await?;
    Ok(AdminCleanup {
        audit_events,
        idempotency_records,
    })
}

fn time_field(
    query: &Query,
    key: &str,
    request_id: RequestId,
) -> Result<Option<OffsetDateTime>, Rejection> {
    query
        .raw(key)
        .map(|value| {
            Timestamp::parse(value).map(Timestamp::get).map_err(|_| {
                reject(
                    Problem::invalid_field(key, FieldErrorCode::Invalid),
                    request_id,
                )
            })
        })
        .transpose()
}

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    uri: Uri,
) -> Response {
    respond(list_audit(&state, request_id, &context, &uri).await)
}

async fn list_audit(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    uri: &Uri,
) -> Result<Response, Rejection> {
    let query = Query::parse(
        uri.query(),
        &[
            "period", "from", "to", "q", "category", "result", "cursor", "limit",
        ],
        request_id,
    )?;
    let period = query.one_of(
        "period",
        &[
            ("24h", Duration::hours(24)),
            ("7d", Duration::days(7)),
            ("30d", Duration::days(30)),
        ],
        request_id,
    )?;
    let category = query.one_of(
        "category",
        &[
            ("sign_in", AuditCategory::SignIn),
            ("devices", AuditCategory::Devices),
            ("credentials", AuditCategory::Credentials),
            ("admin", AuditCategory::Admin),
            ("server", AuditCategory::Server),
        ],
        request_id,
    )?;
    let result = query.one_of(
        "result",
        &[("ok", AuditResult::Ok), ("fail", AuditResult::Fail)],
        request_id,
    )?;
    let (from, to) = match period {
        Some(period) => (Some(state.tokens.now() - period), None),
        None => (
            time_field(&query, "from", request_id)?,
            time_field(&query, "to", request_id)?,
        ),
    };
    let filter = AuditFilter {
        from,
        to,
        q: query.text("q", request_id)?,
        category: category.map(views::category),
        result: result.map(views::result),
        actor: None,
        aliases: views::CONTRACT_CODES,
    };
    let limit = query.limit(DEFAULT_AUDIT_LIMIT, request_id)?;
    let before = cursor::read_time_cursor(&query, CursorKind::Audit, request_id)?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut rows = audit_query::page(
        state.tokens.pool(),
        &context.scope,
        &filter,
        before,
        i64::from(limit) + 1,
    )
    .await
    .map_err(failed)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next_cursor = rows
        .last()
        .filter(|_| more)
        .and_then(|last| cursor::time_cursor(CursorKind::Audit, last.at, last.id));
    let page = AuditPage {
        items: rows.iter().map(views::audit_entry).collect(),
        next_cursor,
        total: None,
    };
    Ok(request::json(StatusCode::OK, &page, None, request_id))
}
