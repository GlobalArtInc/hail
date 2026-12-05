use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::time::Duration;

use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use sqlx::PgPool;
use zeroize::Zeroizing;

use super::lockout::NetworkGroup;
use crate::secrets::{PURPOSE_SIGNIN_FAILURE_KEY, SecretError, SecretRef, SecretStore};
use crate::store::refresh_families::TokenHash;
use crate::store::{OrgScope, StoreError, signin_keys};

pub const KEY_BYTES: usize = 32;
const KEY_LOCK: i64 = 0x6861_696c_5f73_6b79;
const SECRET_TIMEOUT: Duration = Duration::from_secs(10);
const NAME_CONTEXT: u8 = 0;
const NETWORK_CONTEXT: u8 = 1;
const KNOWN_NETWORK_CONTEXT: u8 = 2;
const REQUEST_CONTEXT: u8 = 3;

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("cannot use the sign-in failure key in the secret store: {0}")]
    Secret(#[source] SecretError),
    #[error("the sign-in failure key reference is malformed")]
    Corrupt,
    #[error("the sign-in failure key does not have {KEY_BYTES} bytes")]
    Length,
    #[error("the secret store did not answer within {}s", SECRET_TIMEOUT.as_secs())]
    Timeout,
    #[error("the system random number generator failed")]
    Random,
}

impl From<sqlx::Error> for KeyError {
    fn from(error: sqlx::Error) -> KeyError {
        KeyError::Store(error.into())
    }
}

pub struct FailureKey {
    key: hmac::Key,
}

impl fmt::Debug for FailureKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FailureKey(<redacted>)")
    }
}

fn digest(tag: hmac::Tag) -> TokenHash {
    let mut out = [0_u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

impl FailureKey {
    fn from_bytes(bytes: &[u8]) -> Result<FailureKey, KeyError> {
        if bytes.len() != KEY_BYTES {
            return Err(KeyError::Length);
        }
        Ok(FailureKey {
            key: hmac::Key::new(hmac::HMAC_SHA256, bytes),
        })
    }

    pub fn name(&self, scope: &OrgScope, normalized_name: &str) -> TokenHash {
        let mut context = hmac::Context::with_key(&self.key);
        context.update(scope.org_id().as_bytes());
        context.update(&[NAME_CONTEXT]);
        context.update(normalized_name.as_bytes());
        digest(context.sign())
    }

    pub fn request(&self, scope: &OrgScope, route: &str, body: &[u8]) -> TokenHash {
        let mut context = hmac::Context::with_key(&self.key);
        context.update(scope.org_id().as_bytes());
        context.update(&[REQUEST_CONTEXT]);
        context.update(&u64::try_from(route.len()).unwrap_or(u64::MAX).to_be_bytes());
        context.update(route.as_bytes());
        context.update(body);
        digest(context.sign())
    }

    pub fn network(
        &self,
        scope: &OrgScope,
        normalized_name: &str,
        group: &NetworkGroup,
    ) -> TokenHash {
        self.grouped(NETWORK_CONTEXT, scope, normalized_name, group)
    }

    pub fn known_network(
        &self,
        scope: &OrgScope,
        normalized_name: &str,
        group: &NetworkGroup,
    ) -> Option<TokenHash> {
        if *group == NetworkGroup::Unknown {
            return None;
        }
        Some(self.grouped(KNOWN_NETWORK_CONTEXT, scope, normalized_name, group))
    }

    fn grouped(
        &self,
        domain: u8,
        scope: &OrgScope,
        normalized_name: &str,
        group: &NetworkGroup,
    ) -> TokenHash {
        let encoded = group.encode();
        let mut context = hmac::Context::with_key(&self.key);
        context.update(scope.org_id().as_bytes());
        context.update(&[domain]);
        context.update(&[u8::try_from(encoded.len()).unwrap_or(u8::MAX)]);
        context.update(&encoded);
        context.update(normalized_name.as_bytes());
        digest(context.sign())
    }
}

async fn bounded<T>(work: impl Future<Output = Result<T, SecretError>>) -> Result<T, KeyError> {
    match tokio::time::timeout(SECRET_TIMEOUT, work).await {
        Ok(result) => result.map_err(KeyError::Secret),
        Err(_) => Err(KeyError::Timeout),
    }
}

async fn open(
    secrets: &dyn SecretStore,
    scope: &OrgScope,
    reference: &str,
) -> Result<FailureKey, KeyError> {
    let reference = SecretRef::from_str(reference).map_err(|_| KeyError::Corrupt)?;
    let material = bounded(secrets.get(scope, PURPOSE_SIGNIN_FAILURE_KEY, &reference)).await?;
    FailureKey::from_bytes(&material)
}

pub async fn load_or_create(
    pool: &PgPool,
    secrets: &dyn SecretStore,
    scope: &OrgScope,
) -> Result<FailureKey, KeyError> {
    if let Some(reference) = signin_keys::find(pool, scope).await? {
        return open(secrets, scope, &reference).await;
    }
    let mut material = Zeroizing::new([0_u8; KEY_BYTES]);
    SystemRandom::new()
        .fill(material.as_mut())
        .map_err(|_| KeyError::Random)?;
    let staged = bounded(secrets.put(scope, PURPOSE_SIGNIN_FAILURE_KEY, material.as_ref())).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("select pg_advisory_xact_lock($1)")
        .bind(KEY_LOCK)
        .execute(&mut *tx)
        .await?;
    if signin_keys::insert(&mut *tx, scope, &staged.to_string()).await? {
        tx.commit().await?;
        return FailureKey::from_bytes(material.as_ref());
    }
    tx.rollback().await?;
    match bounded(secrets.delete(scope, PURPOSE_SIGNIN_FAILURE_KEY, &staged)).await {
        Ok(()) | Err(KeyError::Secret(SecretError::NotFound)) => {}
        Err(error) => tracing::warn!(
            secret_ref = %staged,
            %error,
            "cannot delete an unused sign-in failure key"
        ),
    }
    let reference = signin_keys::find(pool, scope)
        .await?
        .ok_or(KeyError::Corrupt)?;
    open(secrets, scope, &reference).await
}
