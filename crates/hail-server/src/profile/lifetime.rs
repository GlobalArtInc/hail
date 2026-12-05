use std::ops::RangeInclusive;

use sqlx::PgExecutor;
use time::Duration;
use uuid::Uuid;

use super::build::layers_from;
use super::merge::{PolicyLayers, merge};
use crate::store::{OrgScope, StoreError, policies};

pub const SESSION_LIFETIME_DAYS: RangeInclusive<u32> = 1..=365;

pub fn session_lifetime_of(layers: &PolicyLayers) -> Option<Duration> {
    merge(layers)
        .policy
        .session_lifetime_days
        .filter(|days| SESSION_LIFETIME_DAYS.contains(days))
        .map(|days| Duration::days(i64::from(days)))
}

pub async fn session_lifetime<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<Duration>, StoreError> {
    let stored = policies::layers_for_user(db, scope, user_id).await?;
    Ok(session_lifetime_of(&layers_from(stored)?))
}
