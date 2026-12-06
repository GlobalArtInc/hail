use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::audit::AuditCursor;
use super::{OrgScope, StoreError, column};

pub const PURGE_BATCH: i64 = 5000;

macro_rules! entry_select {
    () => {
        "select e.id, e.at, e.actor, e.action, e.target, e.details, \
         u.id as actor_id, u.email as actor_email, u.display_name as actor_display_name \
         from audit_event e left join app_user u \
         on u.org_id = e.org_id and e.actor = 'user:' || u.id::text "
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditRow {
    pub id: Uuid,
    pub at: OffsetDateTime,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub details: Value,
    pub actor_user: Option<Uuid>,
    pub actor_name: Option<String>,
}

impl AuditRow {
    pub fn cursor(&self) -> AuditCursor {
        AuditCursor {
            at: self.at,
            id: self.id,
        }
    }

    fn from_row(row: &PgRow) -> Result<AuditRow, StoreError> {
        let display_name: Option<String> = column(row, "actor_display_name")?;
        let email: Option<String> = column(row, "actor_email")?;
        Ok(AuditRow {
            id: column(row, "id")?,
            at: column(row, "at")?,
            actor: column(row, "actor")?,
            action: column(row, "action")?,
            target: column(row, "target")?,
            details: column(row, "details")?,
            actor_user: column(row, "actor_id")?,
            actor_name: display_name.or(email),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionSet {
    pub codes: Vec<String>,
    pub prefixes: Vec<String>,
    pub negate: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditFilter {
    pub from: Option<OffsetDateTime>,
    pub to: Option<OffsetDateTime>,
    pub q: Option<String>,
    pub category: Option<ActionSet>,
    pub result: Option<ActionSet>,
    pub actor: Option<String>,
    pub aliases: &'static [(&'static str, &'static str)],
}

pub async fn page<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &AuditFilter,
    before: Option<AuditCursor>,
    limit: i64,
) -> Result<Vec<AuditRow>, StoreError> {
    let category = filter.category.as_ref();
    let result = filter.result.as_ref();
    let rows = sqlx::query(concat!(
        entry_select!(),
        "where e.org_id = $1 ",
        "and ($2::timestamptz is null or e.at >= $2) ",
        "and ($3::timestamptz is null or e.at <= $3) ",
        "and ($4::text is null or strpos(lower(coalesce((select c.shown from \
         unnest($15::text[], $16::text[]) as c(stored, shown) where c.stored = e.action), \
         e.action)), lower($4)) > 0 ",
        "or strpos(lower(coalesce(e.target, '')), lower($4)) > 0 ",
        "or strpos(lower(coalesce(u.display_name, u.email, '')), lower($4)) > 0) ",
        "and ($5::text[] is null or ((e.action = any($5) ",
        "or split_part(e.action, '.', 1) || '.' = any($6)) <> $7)) ",
        "and ($8::text[] is null or ((e.action = any($8) ",
        "or split_part(e.action, '.', 1) || '.' = any($9)) <> $10)) ",
        "and ($11::text is null or e.actor = $11) ",
        "and ($12::timestamptz is null or (e.at, e.id) < ($12, $13)) ",
        "order by e.at desc, e.id desc limit $14"
    ))
    .bind(scope.org_id())
    .bind(filter.from)
    .bind(filter.to)
    .bind(filter.q.as_deref())
    .bind(category.map(|set| set.codes.as_slice()))
    .bind(
        category
            .map(|set| set.prefixes.as_slice())
            .unwrap_or_default(),
    )
    .bind(category.is_some_and(|set| set.negate))
    .bind(result.map(|set| set.codes.as_slice()))
    .bind(
        result
            .map(|set| set.prefixes.as_slice())
            .unwrap_or_default(),
    )
    .bind(result.is_some_and(|set| set.negate))
    .bind(filter.actor.as_deref())
    .bind(before.map(|cursor| cursor.at))
    .bind(before.map(|cursor| cursor.id))
    .bind(limit)
    .bind(
        filter
            .aliases
            .iter()
            .map(|(stored, _)| *stored)
            .collect::<Vec<_>>(),
    )
    .bind(
        filter
            .aliases
            .iter()
            .map(|(_, shown)| *shown)
            .collect::<Vec<_>>(),
    )
    .fetch_all(db)
    .await?;
    rows.iter().map(AuditRow::from_row).collect()
}

pub async fn purge_older_than<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    retention: std::time::Duration,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from audit_event where org_id = $1 and id in \
         (select id from audit_event where org_id = $1 \
         and at < now() - make_interval(secs => $2) order by at, id limit $3)",
    )
    .bind(scope.org_id())
    .bind(retention.as_secs_f64())
    .bind(PURGE_BATCH)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
