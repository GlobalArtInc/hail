pub mod admin_account_order;
pub mod admin_devices;
pub mod admin_groups;
pub mod admin_idempotency;
pub mod admin_roles;
pub mod admin_user_changes;
pub mod admin_users;
pub mod assignments;
pub mod audit;
pub mod audit_query;
pub mod auth_methods;
pub mod authorization_codes;
pub mod avatars;
pub mod console_sessions;
pub mod devices;
pub mod directory;
mod error;
pub mod events;
pub mod groups;
pub mod identity_links;
pub mod known_networks;
pub mod organisations;
pub mod policies;
pub mod refresh_families;
mod scope;
pub mod sessions;
pub mod signin_failures;
pub mod signin_keys;
pub mod signin_sessions;
pub mod signing_keys;
pub mod sip_accounts;
pub mod sip_admin_accounts;
pub mod sip_admin_assignments;
pub mod sip_admin_servers;
pub mod sip_servers;
pub mod user_passwords;
pub mod users;

use sqlx::postgres::{PgQueryResult, PgRow};
use sqlx::{Decode, Postgres, Row, Type};

pub use error::StoreError;
pub use scope::{OrgScope, ensure_single_organisation, ensure_single_organisation_in};

fn column<'r, T>(row: &'r PgRow, name: &'static str) -> Result<T, StoreError>
where
    T: Decode<'r, Postgres> + Type<Postgres>,
{
    row.try_get(name).map_err(|_| StoreError::Malformed(name))
}

fn parsed<T>(
    row: &PgRow,
    name: &'static str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<T, StoreError> {
    let text: String = column(row, name)?;
    parse(&text).ok_or(StoreError::Malformed(name))
}

fn found<T>(value: Option<T>) -> Result<T, StoreError> {
    value.ok_or(StoreError::NotFound)
}

fn one_affected(result: PgQueryResult) -> Result<(), StoreError> {
    match result.rows_affected() {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}
