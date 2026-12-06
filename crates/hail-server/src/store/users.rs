use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{Acquire, PgExecutor, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

use super::user_passwords::PasswordRecord;
use super::{OrgScope, StoreError, column, events, found, parsed, sessions};
use crate::passwords::normalize_username;

macro_rules! columns {
    () => {
        "id, email, display_name, status, attributes, must_change_password, dev_seeded, created_at, updated_at"
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserStatus {
    Active,
    Disabled,
}

impl UserStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            UserStatus::Active => "active",
            UserStatus::Disabled => "disabled",
        }
    }

    pub(super) fn parse(text: &str) -> Option<UserStatus> {
        match text {
            "active" => Some(UserStatus::Active),
            "disabled" => Some(UserStatus::Disabled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub status: UserStatus,
    pub attributes: Value,
    pub must_change_password: bool,
    pub dev_seeded: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl User {
    fn from_row(row: &PgRow) -> Result<User, StoreError> {
        Ok(User {
            id: column(row, "id")?,
            email: column(row, "email")?,
            display_name: column(row, "display_name")?,
            status: parsed(row, "status", UserStatus::parse)?,
            attributes: column(row, "attributes")?,
            must_change_password: column(row, "must_change_password")?,
            dev_seeded: column(row, "dev_seeded")?,
            created_at: column(row, "created_at")?,
            updated_at: column(row, "updated_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewUser {
    pub email: String,
    pub display_name: Option<String>,
    pub attributes: Value,
    pub must_change_password: bool,
    pub dev_seeded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserChanges {
    pub email: String,
    pub display_name: Option<String>,
    pub attributes: Value,
    pub must_change_password: bool,
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user: &NewUser,
) -> Result<User, StoreError> {
    let row = sqlx::query(concat!(
        "insert into app_user (id, org_id, email, display_name, attributes, must_change_password, dev_seeded) ",
        "values ($1, $2, $3, $4, $5, $6, $7) returning ",
        columns!()
    ))
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(normalize_username(&user.email))
    .bind(&user.display_name)
    .bind(&user.attributes)
    .bind(user.must_change_password)
    .bind(user.dev_seeded)
    .fetch_one(db)
    .await?;
    User::from_row(&row)
}

pub async fn find_by_id<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<User>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from app_user where org_id = $1 and id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(User::from_row).transpose()
}

pub async fn find_by_email<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    email: &str,
) -> Result<Option<User>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from app_user where org_id = $1 and lower(email) = lower($2)"
    ))
    .bind(scope.org_id())
    .bind(normalize_username(email))
    .fetch_optional(db)
    .await?;
    row.as_ref().map(User::from_row).transpose()
}

pub async fn list<'c>(db: impl PgExecutor<'c>, scope: &OrgScope) -> Result<Vec<User>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        columns!(),
        " from app_user where org_id = $1 order by lower(email), id"
    ))
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(User::from_row).collect()
}

pub async fn any<'c>(db: impl PgExecutor<'c>, scope: &OrgScope) -> Result<bool, StoreError> {
    Ok(
        sqlx::query_scalar("select exists (select 1 from app_user where org_id = $1)")
            .bind(scope.org_id())
            .fetch_one(db)
            .await?,
    )
}

pub async fn dev_seeded<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<Uuid>, StoreError> {
    Ok(
        sqlx::query_scalar("select id from app_user where org_id = $1 and dev_seeded order by id")
            .bind(scope.org_id())
            .fetch_all(db)
            .await?,
    )
}

pub async fn update<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    changes: &UserChanges,
) -> Result<User, StoreError> {
    let row = sqlx::query(concat!(
        "update app_user set email = $3, display_name = $4, attributes = $5, ",
        "must_change_password = $6, updated_at = now() ",
        "where org_id = $1 and id = $2 returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(normalize_username(&changes.email))
    .bind(&changes.display_name)
    .bind(&changes.attributes)
    .bind(changes.must_change_password)
    .fetch_optional(db)
    .await?;
    User::from_row(&found(row)?)
}

pub async fn set_status<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    id: Uuid,
    status: UserStatus,
) -> Result<User, StoreError> {
    let mut tx = db.begin().await?;
    let locked: Option<Uuid> =
        sqlx::query_scalar("select id from app_user where org_id = $1 and id = $2 for update")
            .bind(scope.org_id())
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    found(locked)?;
    let row = sqlx::query(concat!(
        "update app_user set status = $3, updated_at = now() ",
        "where org_id = $1 and id = $2 returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(status.as_str())
    .fetch_one(&mut *tx)
    .await?;
    let user = User::from_row(&row)?;
    if status == UserStatus::Disabled {
        let revoked = sessions::revoke_user_sessions(&mut tx, scope, id, None).await?;
        events::sessions_revoked(&mut tx, scope, &revoked).await?;
    }
    tx.commit().await?;
    Ok(user)
}

pub async fn find_for_sign_in<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    email: &str,
) -> Result<Option<(User, Option<PasswordRecord>)>, StoreError> {
    let row = sqlx::query(
        "select u.id, u.email, u.display_name, u.status, u.attributes, u.must_change_password, \
         u.dev_seeded, u.created_at, u.updated_at, p.user_id, p.hash, p.must_change, \
         p.changed_at, p.created_at as password_created_at \
         from app_user u left join user_password p on p.org_id = u.org_id and p.user_id = u.id \
         where u.org_id = $1 and lower(u.email) = lower($2)",
    )
    .bind(scope.org_id())
    .bind(email)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let user = User::from_row(&row)?;
    let password_user: Option<Uuid> = column(&row, "user_id")?;
    let password = match password_user {
        Some(user_id) => Some(PasswordRecord {
            user_id,
            hash: column(&row, "hash")?,
            must_change: column(&row, "must_change")?,
            changed_at: column(&row, "changed_at")?,
            created_at: column(&row, "password_created_at")?,
        }),
        None => None,
    };
    Ok(Some((user, password)))
}

pub async fn status_for_share<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<(UserStatus, bool)>, StoreError> {
    let row = sqlx::query(
        "select status, must_change_password from app_user where org_id = $1 and id = $2 for share",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some((
        parsed(&row, "status", UserStatus::parse)?,
        column(&row, "must_change_password")?,
    )))
}

pub async fn set_must_change_password<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    must_change: bool,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update app_user set must_change_password = $3, updated_at = now() \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(must_change)
    .execute(db)
    .await?;
    super::one_affected(result)
}

pub async fn disable<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<User, StoreError> {
    set_status(db, scope, id, UserStatus::Disabled).await
}
