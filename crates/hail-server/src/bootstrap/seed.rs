use hail_proto::Secret;
use serde_json::json;
use sqlx::{Connection, PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::config::OrganisationConfig;
use crate::passwords::{self, PasswordError, PasswordHasher};
use crate::store::admin_roles::{self, AdminRole};
use crate::store::audit::{self, AuditActor, NewAuditEvent};
use crate::store::users::{self, NewUser};
use crate::store::{self, OrgScope, StoreError, auth_methods};

pub const USER_CREATED: &str = "user.created";
pub const DEV_MODE_ENABLED: &str = "dev_mode_enabled";
pub const DEV_ADMIN: &str = "admin";
pub(super) const DEV_PASSWORD: &str = "admin";

#[derive(Debug, thiserror::Error)]
pub enum SeedError {
    #[error(transparent)]
    Password(#[from] PasswordError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for SeedError {
    fn from(error: sqlx::Error) -> SeedError {
        SeedError::Store(error.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordSource {
    Generated,
    File,
    Development,
}

impl PasswordSource {
    fn label(self) -> &'static str {
        match self {
            PasswordSource::Generated => "generated",
            PasswordSource::File => "file",
            PasswordSource::Development => "development",
        }
    }
}

pub(super) struct FirstAdmin<'a> {
    pub email: &'a str,
    pub password: &'a Secret,
    pub source: PasswordSource,
}

pub(super) async fn locked<'c>(
    connection: &'c mut PgConnection,
    organisation: &OrganisationConfig,
) -> Result<(Transaction<'c, Postgres>, OrgScope), SeedError> {
    let mut tx = connection.begin().await?;
    let (scope, _) =
        store::ensure_single_organisation_in(&mut tx, &organisation.name, &organisation.slug)
            .await?;
    auth_methods::ensure_default_password_method(&mut *tx, &scope).await?;
    Ok((tx, scope))
}

pub(super) async fn create_first_admin(
    tx: &mut PgConnection,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    admin: &FirstAdmin<'_>,
) -> Result<Option<Uuid>, SeedError> {
    if users::any(&mut *tx, scope).await? {
        return Ok(None);
    }
    let dev_seeded = admin.source == PasswordSource::Development;
    let must_change = !dev_seeded;
    let user = users::create(
        &mut *tx,
        scope,
        &NewUser {
            email: admin.email.to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: must_change,
            dev_seeded,
        },
    )
    .await?;
    passwords::set_password(
        &mut *tx,
        scope,
        hasher,
        user.id,
        admin.password,
        must_change,
    )
    .await?;
    admin_roles::grant(&mut *tx, scope, user.id, AdminRole::Admin).await?;
    audit::append(
        &mut *tx,
        scope,
        &NewAuditEvent {
            actor: AuditActor::System.to_string(),
            action: USER_CREATED.to_owned(),
            target: Some(format!("user:{}", user.id)),
            details: json!({
                "role": AdminRole::Admin.as_str(),
                "must_change_password": must_change,
                "dev_seeded": dev_seeded,
                "password": admin.source.label(),
            }),
        },
    )
    .await?;
    Ok(Some(user.id))
}

pub(super) async fn start_development(
    connection: &mut PgConnection,
    organisation: &OrganisationConfig,
    hasher: &PasswordHasher,
    allow_remote: bool,
) -> Result<bool, SeedError> {
    let (mut tx, scope) = locked(connection, organisation).await?;
    let password = Secret::new(DEV_PASSWORD);
    let seeded = create_first_admin(
        &mut tx,
        &scope,
        hasher,
        &FirstAdmin {
            email: DEV_ADMIN,
            password: &password,
            source: PasswordSource::Development,
        },
    )
    .await?;
    audit::append(
        &mut *tx,
        &scope,
        &NewAuditEvent {
            actor: AuditActor::System.to_string(),
            action: DEV_MODE_ENABLED.to_owned(),
            target: None,
            details: json!({ "allow_remote": allow_remote }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(seeded.is_some())
}

pub(super) async fn account_with_development_password(
    connection: &mut PgConnection,
    hasher: &PasswordHasher,
) -> Result<Option<String>, SeedError> {
    let scope = OrgScope::single(&mut *connection).await?;
    let password = Secret::new(DEV_PASSWORD);
    for user_id in users::dev_seeded(&mut *connection, &scope).await? {
        if passwords::verify(&mut *connection, &scope, hasher, user_id, &password).await? {
            let user = users::find_by_id(&mut *connection, &scope, user_id).await?;
            return Ok(Some(
                user.map_or_else(|| format!("user:{user_id}"), |user| user.email),
            ));
        }
    }
    Ok(None)
}
