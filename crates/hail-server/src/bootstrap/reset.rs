use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use hail_proto::Secret;
use sqlx::PgPool;

use super::init::{one_time_password, read_password_file};
use super::seed::PasswordSource;
use crate::config::Config;
use crate::db;
use crate::passwords::{
    self, PasswordHasher, PasswordReset, PolicyCheck, Reset, normalize_username,
};
use crate::secrets::{Keyring, PgSecretStore};
use crate::signin::load_or_create_key;
use crate::store::audit::AuditActor;
use crate::store::{OrgScope, users};

#[derive(Debug, thiserror::Error)]
#[error("no account signs in as {email:?}")]
pub struct UnknownAccount {
    email: String,
}

fn announce(
    out: &mut impl Write,
    email: &str,
    password: &Secret,
    source: PasswordSource,
    reset: &PasswordReset,
) -> io::Result<()> {
    writeln!(
        out,
        "reset the password of {email:?} and signed out {} sessions; the next sign-in asks for a new password",
        reset.revoked_sessions
    )?;
    if source == PasswordSource::Generated {
        writeln!(out, "one-time password: {}", password.expose())?;
    }
    out.flush()
}

async fn reset_on(
    pool: &PgPool,
    config: &Config,
    keyring: Keyring,
    hasher: &PasswordHasher,
    email: &str,
    password: &Secret,
    source: PasswordSource,
) -> anyhow::Result<()> {
    let scope = OrgScope::single(pool)
        .await
        .context("cannot find the organisation")?;
    let user = users::find_by_email(pool, &scope, email)
        .await
        .context("cannot look up the account")?
        .ok_or_else(|| UnknownAccount {
            email: normalize_username(email),
        })?;
    let secrets = PgSecretStore::new(pool.clone(), Arc::new(keyring));
    let failure_key = load_or_create_key(pool, &secrets, &scope)
        .await
        .context("cannot open the sign-in failure key")?;
    let policy = config.signin.settings().policy;
    let check = match source {
        PasswordSource::File => PolicyCheck::Enforce(&policy),
        PasswordSource::Generated | PasswordSource::Development => PolicyCheck::Skip,
    };
    let reset = passwords::reset_password(
        pool,
        &scope,
        hasher,
        &failure_key,
        Reset {
            user_id: user.id,
            password,
            must_change: true,
            policy: check,
            actor: AuditActor::System,
            end_sessions: true,
            context: None,
        },
    )
    .await
    .context("cannot reset the password")?;
    announce(
        &mut io::stdout().lock(),
        &user.email,
        password,
        source,
        &reset,
    )
    .context("the password was reset but cannot be printed; run `admin reset-password` again")
}

pub async fn reset_password(
    mut config: Config,
    email: &str,
    password_file: Option<&Path>,
) -> anyhow::Result<()> {
    let (password, source) = match password_file {
        Some(path) => (read_password_file(path)?, PasswordSource::File),
        None => (one_time_password()?, PasswordSource::Generated),
    };
    let keyring = Keyring::load(&mut config.secrets).context("invalid configuration")?;
    let settings = config.signin.hash_settings();
    let hasher = tokio::task::spawn_blocking(move || PasswordHasher::new(&settings))
        .await
        .context("cannot set up password hashing")?
        .context("cannot set up password hashing")?;
    let pool = db::pool(&config.database)?;
    let result = reset_on(&pool, &config, keyring, &hasher, email, &password, source).await;
    pool.close().await;
    result
}
