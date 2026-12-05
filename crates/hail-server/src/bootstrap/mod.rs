mod init;
mod mode;
mod reset;
mod seed;

use sqlx::PgConnection;

use crate::config::OrganisationConfig;
use crate::passwords::PasswordHasher;

pub use init::{
    InitError, ONE_TIME_PASSWORD_CHARS, admin_email, init, one_time_password, read_password_file,
};
pub use mode::{
    ALLOW_REMOTE_ENV, DEV_MODE_ENV, DEV_ORGANISATION_NAME, DEV_ORGANISATION_SLUG, Mode, ModeError,
    is_loopback,
};
pub use reset::reset_password;
pub use seed::{DEV_ADMIN, DEV_MODE_ENABLED, PasswordSource, SeedError, USER_CREATED};

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(
        "the development account {email:?} still accepts the development password, so this database cannot run in production mode; set a new password with `hail-server admin reset-password --email {email:?}`, or start with {DEV_MODE_ENV}=1"
    )]
    DevelopmentPassword { email: String },
    #[error("cannot prepare development mode")]
    Development(#[source] SeedError),
    #[error("cannot check for development accounts")]
    Guard(#[source] SeedError),
}

pub async fn on_start(
    mode: Mode,
    connection: &mut PgConnection,
    organisation: &OrganisationConfig,
    hasher: &PasswordHasher,
) -> Result<(), StartError> {
    match mode {
        Mode::Development { allow_remote } => {
            let seeded = seed::start_development(connection, organisation, hasher, allow_remote)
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
            match seed::account_with_development_password(connection, hasher)
                .await
                .map_err(StartError::Guard)?
            {
                Some(email) => Err(StartError::DevelopmentPassword { email }),
                None => Ok(()),
            }
        }
    }
}
