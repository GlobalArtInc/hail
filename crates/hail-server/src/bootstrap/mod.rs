mod init;
mod mode;
mod seed;

use sqlx::PgPool;

use crate::config::OrganisationConfig;
use crate::passwords::PasswordHasher;

pub use init::{
    InitError, ONE_TIME_PASSWORD_CHARS, admin_email, init, one_time_password, read_password_file,
};
pub use mode::{
    ALLOW_REMOTE_ENV, DEV_MODE_ENV, DEV_ORGANISATION_NAME, DEV_ORGANISATION_SLUG, Mode, ModeError,
    is_loopback,
};
pub use seed::{DEV_ADMIN, DEV_MODE_ENABLED, PasswordSource, SeedError, USER_CREATED};

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(
        "a development account still accepts the development password, so this database cannot run in production mode; set a new password with `hail-server admin reset-password`, or start with {DEV_MODE_ENV}=1"
    )]
    DevelopmentPassword,
    #[error("cannot prepare development mode")]
    Development(#[source] SeedError),
    #[error("cannot check for development accounts")]
    Guard(#[source] SeedError),
}

pub async fn on_start(
    mode: Mode,
    pool: &PgPool,
    organisation: &OrganisationConfig,
    hasher: &PasswordHasher,
) -> Result<(), StartError> {
    match mode {
        Mode::Development { allow_remote } => {
            let seeded = seed::start_development(pool, organisation, hasher, allow_remote)
                .await
                .map_err(StartError::Development)?;
            if seeded {
                tracing::warn!(
                    username = DEV_ADMIN,
                    "seeded the development administrator with the development password"
                );
            }
            Ok(())
        }
        Mode::Production => {
            if seed::development_password_verifies(pool, hasher)
                .await
                .map_err(StartError::Guard)?
            {
                return Err(StartError::DevelopmentPassword);
            }
            Ok(())
        }
    }
}
