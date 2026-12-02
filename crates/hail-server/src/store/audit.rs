use std::fmt;

use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column};

pub const MAX_PAGE: u32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditActor {
    System,
    User(Uuid),
}

impl fmt::Display for AuditActor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditActor::System => formatter.write_str("system"),
            AuditActor::User(id) => write!(formatter, "user:{id}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditEvent {
    pub id: Uuid,
    pub at: OffsetDateTime,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub details: Value,
}

impl AuditEvent {
    pub fn cursor(&self) -> AuditCursor {
        AuditCursor {
            at: self.at,
            id: self.id,
        }
    }

    fn from_row(row: &PgRow) -> Result<AuditEvent, StoreError> {
        Ok(AuditEvent {
            id: column(row, "id")?,
            at: column(row, "at")?,
            actor: column(row, "actor")?,
            action: column(row, "action")?,
            target: column(row, "target")?,
            details: column(row, "details")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditCursor {
    pub at: OffsetDateTime,
    pub id: Uuid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewAuditEvent {
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub details: Value,
}

pub async fn append<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    event: &NewAuditEvent,
) -> Result<AuditEvent, StoreError> {
    let row = sqlx::query(
        "insert into audit_event (id, org_id, at, actor, action, target, details) \
         values ($1, $2, clock_timestamp(), $3, $4, $5, $6) \
         returning id, at, actor, action, target, details",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(&event.actor)
    .bind(&event.action)
    .bind(&event.target)
    .bind(&event.details)
    .fetch_one(db)
    .await?;
    AuditEvent::from_row(&row)
}

pub async fn page<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    before: Option<AuditCursor>,
    limit: u32,
) -> Result<Vec<AuditEvent>, StoreError> {
    let limit = i64::from(limit.clamp(1, MAX_PAGE));
    let rows = match before {
        None => {
            sqlx::query(
                "select id, at, actor, action, target, details from audit_event \
                 where org_id = $1 order by at desc, id desc limit $2",
            )
            .bind(scope.org_id())
            .bind(limit)
            .fetch_all(db)
            .await?
        }
        Some(cursor) => {
            sqlx::query(
                "select id, at, actor, action, target, details from audit_event \
                 where org_id = $1 and (at, id) < ($2, $3) order by at desc, id desc limit $4",
            )
            .bind(scope.org_id())
            .bind(cursor.at)
            .bind(cursor.id)
            .bind(limit)
            .fetch_all(db)
            .await?
        }
    };
    rows.iter().map(AuditEvent::from_row).collect()
}
