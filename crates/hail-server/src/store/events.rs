use hail_proto::events::EventType;
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{OrgScope, StoreError, column};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevokedSession {
    pub id: Uuid,
    pub user_id: Uuid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent<'a> {
    pub user_id: Uuid,
    pub kind: EventType,
    pub session_id: Option<Uuid>,
    pub device_id: Option<Uuid>,
    pub data: Option<&'a Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub id: i64,
    pub kind: EventType,
    pub data: Option<Value>,
    pub created_at: OffsetDateTime,
}

impl StoredEvent {
    fn from_row(row: &PgRow) -> Result<StoredEvent, StoreError> {
        let kind: String = column(row, "kind")?;
        Ok(StoredEvent {
            id: column(row, "id")?,
            kind: EventType::from(kind),
            data: column(row, "data")?,
            created_at: column(row, "created_at")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reader {
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub device_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Position {
    pub last_id: i64,
    pub first_kept: Option<i64>,
}

pub async fn append(
    connection: &mut PgConnection,
    scope: &OrgScope,
    event: &NewEvent<'_>,
) -> Result<i64, StoreError> {
    let id: i64 = sqlx::query_scalar(
        "insert into event_stream (org_id, user_id, last_id) values ($1, $2, 1) \
         on conflict (org_id, user_id) do update set last_id = event_stream.last_id + 1 \
         returning last_id",
    )
    .bind(scope.org_id())
    .bind(event.user_id)
    .fetch_one(&mut *connection)
    .await?;
    sqlx::query(
        "insert into event (org_id, user_id, id, kind, session_id, device_id, data, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, clock_timestamp())",
    )
    .bind(scope.org_id())
    .bind(event.user_id)
    .bind(id)
    .bind(event.kind.as_str())
    .bind(event.session_id)
    .bind(event.device_id)
    .bind(event.data)
    .execute(&mut *connection)
    .await?;
    Ok(id)
}

pub async fn sessions_revoked(
    connection: &mut PgConnection,
    scope: &OrgScope,
    revoked: &[RevokedSession],
) -> Result<(), StoreError> {
    let mut ordered = revoked.to_vec();
    ordered.sort_by_key(|session| (session.user_id, session.id));
    for session in ordered {
        let event = NewEvent {
            user_id: session.user_id,
            kind: EventType::SessionRevoked,
            session_id: Some(session.id),
            device_id: None,
            data: None,
        };
        append(&mut *connection, scope, &event).await?;
    }
    Ok(())
}

pub async fn device_revoked(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
    device_id: Uuid,
) -> Result<i64, StoreError> {
    let event = NewEvent {
        user_id,
        kind: EventType::DeviceRevoked,
        session_id: None,
        device_id: Some(device_id),
        data: None,
    };
    append(connection, scope, &event).await
}

pub async fn users_changed(
    connection: &mut PgConnection,
    scope: &OrgScope,
    kind: EventType,
    user_ids: &[Uuid],
) -> Result<(), StoreError> {
    let mut ordered = user_ids.to_vec();
    ordered.sort();
    ordered.dedup();
    for user_id in ordered {
        let event = NewEvent {
            user_id,
            kind: kind.clone(),
            session_id: None,
            device_id: None,
            data: None,
        };
        append(&mut *connection, scope, &event).await?;
    }
    Ok(())
}

pub async fn position<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Position, StoreError> {
    let row: Option<(i64, Option<i64>)> = sqlx::query_as(
        "select s.last_id, (select min(e.id) from event e \
         where e.org_id = $1 and e.user_id = s.user_id) as first_kept \
         from event_stream s where s.org_id = $1 and s.user_id = $2",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(
        row.map_or_else(Position::default, |(last_id, first_kept)| Position {
            last_id,
            first_kept,
        }),
    )
}

pub async fn after<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    reader: &Reader,
    after_id: i64,
    limit: i64,
) -> Result<Vec<StoredEvent>, StoreError> {
    let rows = sqlx::query(
        "select id, kind, data, created_at from event \
         where org_id = $1 and user_id = $2 and id > $3 \
         and (session_id is null or session_id = $4) \
         and (device_id is null or device_id = $5) \
         order by id limit $6",
    )
    .bind(scope.org_id())
    .bind(reader.user_id)
    .bind(after_id)
    .bind(reader.session_id)
    .bind(reader.device_id)
    .bind(limit)
    .fetch_all(db)
    .await?;
    rows.iter().map(StoredEvent::from_row).collect()
}

pub async fn delete_older_than<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    age: Duration,
) -> Result<u64, StoreError> {
    let result = sqlx::query("delete from event where org_id = $1 and created_at < now() - $2")
        .bind(scope.org_id())
        .bind(age)
        .execute(db)
        .await?;
    Ok(result.rows_affected())
}
