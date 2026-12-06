use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor};
use time::OffsetDateTime;
use uuid::Uuid;

use super::admin_roles::AdminRole;
use super::refresh_families::TokenHash;
use super::users::UserStatus;
use super::{OrgScope, StoreError, column, events, parsed, sessions};

macro_rules! summary {
    () => {
        "select u.id, u.email, u.display_name, u.status, u.attributes, u.must_change_password, \
         u.created_at, u.version, p.changed_at as password_changed_at, \
         lower(coalesce(u.display_name, u.email)) as sort_key, \
         (select max(s.created_at) from session s where s.org_id = u.org_id and s.user_id = u.id) \
         as last_sign_in, \
         (select count(*) from device d where d.org_id = u.org_id and d.user_id = u.id \
         and d.status = 'active') as device_count, \
         (select count(distinct a.account_id) from assignment a where a.org_id = u.org_id \
         and (a.user_id = u.id or a.group_id in (select m.group_id from group_member m \
         where m.org_id = u.org_id and m.user_id = u.id))) as account_count, \
         array(select r.role from admin_role r where r.org_id = u.org_id and r.user_id = u.id \
         order by r.role) as roles \
         from app_user u left join user_password p on p.org_id = u.org_id and p.user_id = u.id "
    };
}

macro_rules! filters {
    () => {
        "and ($2::text is null or strpos(lower(coalesce(u.display_name, '')), lower($2)) > 0 \
         or strpos(lower(u.email), lower($2)) > 0) \
         and ($3::text is null or u.status = $3) \
         and ($4::uuid[] is null or u.id = any($4)) \
         and ($5::uuid[] is null or u.id <> all($5)) \
         and ($6::uuid is null or exists (select 1 from group_member g where g.org_id = u.org_id \
         and g.group_id = $6 and g.user_id = u.id)) "
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdminUser {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub status: UserStatus,
    pub attributes: Value,
    pub must_change_password: bool,
    pub created_at: OffsetDateTime,
    pub version: i64,
    pub password_changed_at: Option<OffsetDateTime>,
    pub last_sign_in: Option<OffsetDateTime>,
    pub device_count: i64,
    pub account_count: i64,
    pub roles: Vec<AdminRole>,
    pub sort_key: String,
}

impl AdminUser {
    pub fn name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.email)
    }

    fn from_row(row: &PgRow) -> Result<AdminUser, StoreError> {
        Ok(AdminUser {
            id: column(row, "id")?,
            email: column(row, "email")?,
            display_name: column(row, "display_name")?,
            status: parsed(row, "status", UserStatus::parse)?,
            attributes: column(row, "attributes")?,
            must_change_password: column(row, "must_change_password")?,
            created_at: column(row, "created_at")?,
            version: column(row, "version")?,
            password_changed_at: column(row, "password_changed_at")?,
            last_sign_in: column(row, "last_sign_in")?,
            device_count: column(row, "device_count")?,
            account_count: column(row, "account_count")?,
            roles: AdminRole::parse_all(&column::<Vec<String>>(row, "roles")?)?,
            sort_key: column(row, "sort_key")?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserFilter {
    pub q: Option<String>,
    pub status: Option<UserStatus>,
    pub only: Option<Vec<Uuid>>,
    pub except: Option<Vec<Uuid>>,
    pub group_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCursor {
    pub key: String,
    pub id: Uuid,
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &UserFilter,
    after: Option<&NameCursor>,
    limit: i64,
) -> Result<Vec<AdminUser>, StoreError> {
    let rows = sqlx::query(concat!(
        summary!(),
        "where u.org_id = $1 ",
        filters!(),
        "and ($7::text is null or (lower(coalesce(u.display_name, u.email)), u.id) > ($7, $8)) ",
        "order by lower(coalesce(u.display_name, u.email)), u.id limit $9"
    ))
    .bind(scope.org_id())
    .bind(filter.q.as_deref())
    .bind(filter.status.map(UserStatus::as_str))
    .bind(filter.only.as_deref())
    .bind(filter.except.as_deref())
    .bind(filter.group_id)
    .bind(after.map(|cursor| cursor.key.as_str()))
    .bind(after.map(|cursor| cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await?;
    rows.iter().map(AdminUser::from_row).collect()
}

pub async fn count<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &UserFilter,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar(concat!(
        "select count(*) from app_user u where u.org_id = $1 ",
        filters!()
    ))
    .bind(scope.org_id())
    .bind(filter.q.as_deref())
    .bind(filter.status.map(UserStatus::as_str))
    .bind(filter.only.as_deref())
    .bind(filter.except.as_deref())
    .bind(filter.group_id)
    .fetch_one(db)
    .await?)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<AdminUser>, StoreError> {
    let row = sqlx::query(concat!(summary!(), "where u.org_id = $1 and u.id = $2"))
        .bind(scope.org_id())
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.as_ref().map(AdminUser::from_row).transpose()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    pub user_id: Uuid,
    pub group_id: Uuid,
    pub name: String,
}

pub async fn groups_of<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    users: &[Uuid],
) -> Result<Vec<Membership>, StoreError> {
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "select m.user_id, g.id, g.name from group_member m \
         join app_group g on g.org_id = m.org_id and g.id = m.group_id \
         where m.org_id = $1 and m.user_id = any($2) order by g.name, g.id",
    )
    .bind(scope.org_id())
    .bind(users)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, group_id, name)| Membership {
            user_id,
            group_id,
            name,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct LockedUser {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub status: UserStatus,
    pub attributes: Value,
    pub must_change_password: bool,
    pub version: i64,
}

pub async fn lock(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<LockedUser>, StoreError> {
    locked(
        connection,
        scope,
        id,
        "select id, email, display_name, status, attributes, must_change_password, version \
         from app_user where org_id = $1 and id = $2 for update",
    )
    .await
}

pub async fn lock_no_key_update(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<LockedUser>, StoreError> {
    locked(
        connection,
        scope,
        id,
        "select id, email, display_name, status, attributes, must_change_password, version \
         from app_user where org_id = $1 and id = $2 for no key update",
    )
    .await
}

async fn locked(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
    query: &'static str,
) -> Result<Option<LockedUser>, StoreError> {
    let row = sqlx::query(query)
        .bind(scope.org_id())
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(LockedUser {
        id: column(&row, "id")?,
        email: column(&row, "email")?,
        display_name: column(&row, "display_name")?,
        status: parsed(&row, "status", UserStatus::parse)?,
        attributes: column(&row, "attributes")?,
        must_change_password: column(&row, "must_change_password")?,
        version: column(&row, "version")?,
    }))
}

pub async fn lock_admins(
    connection: &mut PgConnection,
    scope: &OrgScope,
) -> Result<Vec<(Uuid, UserStatus)>, StoreError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select u.id, u.status from app_user u join admin_role r \
         on r.org_id = u.org_id and r.user_id = u.id \
         where u.org_id = $1 and r.role = 'admin' order by u.id for no key update of u",
    )
    .bind(scope.org_id())
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(id, status)| {
            UserStatus::parse(&status)
                .map(|status| (id, status))
                .ok_or(StoreError::Malformed("status"))
        })
        .collect()
}

pub async fn lock_password(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<bool>, StoreError> {
    Ok(sqlx::query_scalar(
        "select must_change from user_password where org_id = $1 and user_id = $2 for update",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(&mut *connection)
    .await?)
}

pub async fn set_password_must_change(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
    must_change: bool,
) -> Result<(), StoreError> {
    sqlx::query("update user_password set must_change = $3 where org_id = $1 and user_id = $2")
        .bind(scope.org_id())
        .bind(user_id)
        .bind(must_change)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

pub async fn set_status(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
    status: UserStatus,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update app_user set status = $3, updated_at = now() where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(status.as_str())
    .execute(&mut *connection)
    .await?;
    super::one_affected(result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedOut {
    pub devices: u64,
    pub sessions: u64,
}

pub async fn sign_out_everywhere(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
    revoked_by: Uuid,
) -> Result<SignedOut, StoreError> {
    let mut devices: Vec<Uuid> = sqlx::query_scalar(
        "update device set status = 'revoked', revoked_at = clock_timestamp(), revoked_by = $3 \
         where org_id = $1 and user_id = $2 and status = 'active' returning id",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(revoked_by)
    .fetch_all(&mut *connection)
    .await?;
    devices.sort();
    let revoked = sessions::revoke_user_sessions(connection, scope, user_id, None).await?;
    for device_id in &devices {
        events::device_revoked(connection, scope, user_id, *device_id).await?;
    }
    events::sessions_revoked(connection, scope, &revoked).await?;
    Ok(SignedOut {
        devices: devices.len() as u64,
        sessions: revoked.len() as u64,
    })
}

type CounterRow = (
    Vec<u8>,
    i32,
    OffsetDateTime,
    OffsetDateTime,
    Option<OffsetDateTime>,
);
type AccountRow = (
    Uuid,
    i32,
    Uuid,
    Option<String>,
    String,
    Option<Uuid>,
    Option<String>,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameCounter {
    pub count: i32,
    pub window_start: OffsetDateTime,
    pub last_failure_at: OffsetDateTime,
    pub locked_until: Option<OffsetDateTime>,
}

pub async fn counters<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    keys: &[TokenHash],
) -> Result<Vec<(TokenHash, NameCounter)>, StoreError> {
    let keys: Vec<&[u8]> = keys.iter().map(|key| key.as_slice()).collect();
    let rows: Vec<CounterRow> = sqlx::query_as(
        "select username_hash, count, window_start, last_failure_at, locked_until \
             from signin_failure where org_id = $1 and username_hash = any($2)",
    )
    .bind(scope.org_id())
    .bind(keys)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(
            |(key, count, window_start, last_failure_at, locked_until)| {
                let key: TokenHash = key
                    .try_into()
                    .map_err(|_| StoreError::Malformed("username_hash"))?;
                Ok((
                    key,
                    NameCounter {
                        count,
                        window_start,
                        last_failure_at,
                        locked_until,
                    },
                ))
            },
        )
        .collect()
}

pub async fn locked_counters<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    now: OffsetDateTime,
) -> Result<Vec<TokenHash>, StoreError> {
    let keys: Vec<Vec<u8>> = sqlx::query_scalar(
        "select username_hash from signin_failure where org_id = $1 and locked_until > $2",
    )
    .bind(scope.org_id())
    .bind(now)
    .fetch_all(db)
    .await?;
    keys.into_iter()
        .map(|key| {
            key.try_into()
                .map_err(|_| StoreError::Malformed("username_hash"))
        })
        .collect()
}

pub async fn emails<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<(Uuid, String)>, StoreError> {
    Ok(
        sqlx::query_as("select id, email from app_user where org_id = $1 order by id")
            .bind(scope.org_id())
            .fetch_all(db)
            .await?,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountEntry {
    pub assignment_id: Uuid,
    pub position: i32,
    pub account_id: Uuid,
    pub label: Option<String>,
    pub aor: String,
    pub group: Option<(Uuid, String)>,
}

pub async fn accounts<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<AccountEntry>, StoreError> {
    let rows: Vec<AccountRow> = sqlx::query_as(
        "select a.id, a.position, s.id, s.display_name, s.aor, g.id, g.name \
             from assignment a join sip_account s on s.org_id = a.org_id and s.id = a.account_id \
             left join app_group g on g.org_id = a.org_id and g.id = a.group_id \
             where a.org_id = $1 and (a.user_id = $2 or a.group_id in \
             (select m.group_id from group_member m where m.org_id = $1 and m.user_id = $2)) \
             order by a.position, a.id",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(assignment_id, position, account_id, label, aor, group_id, group_name)| {
                AccountEntry {
                    assignment_id,
                    position,
                    account_id,
                    label,
                    aor,
                    group: group_id.zip(group_name),
                }
            },
        )
        .collect())
}
