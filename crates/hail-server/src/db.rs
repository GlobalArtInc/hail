use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use crate::config::DatabaseConfig;

const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

pub fn migrator() -> Migrator {
    let mut migrator = sqlx::migrate!();
    migrator.set_ignore_missing(true);
    migrator
}

fn connect_options(config: &DatabaseConfig) -> Result<PgConnectOptions> {
    PgConnectOptions::from_str(config.url.expose())
        .map_err(|_| anyhow::anyhow!("database url is not a valid PostgreSQL connection URL"))
}

pub fn describe_target(config: &DatabaseConfig) -> Result<String> {
    let options = connect_options(config)?;
    Ok(format!(
        "{}:{}/{}",
        options.get_host(),
        options.get_port(),
        options.get_database().unwrap_or_default()
    ))
}

pub async fn connect(config: &DatabaseConfig) -> Result<PgPool> {
    let options = connect_options(config)?;
    PgPoolOptions::new()
        .max_connections(config.max_connections)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_with(options)
        .await
        .context("cannot connect to the database")
}

pub async fn migrate(pool: &PgPool, migrator: &Migrator) -> Result<()> {
    migrator
        .run(pool)
        .await
        .context("database migration failed")
}
