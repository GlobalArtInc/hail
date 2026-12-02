use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration as StdDuration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

use super::clock::Clock;
use super::opaque::sha256;
use crate::secrets::{PURPOSE_SIGNING_KEY, SecretError, SecretRef, SecretStore};
use crate::store::audit::{self, NewAuditEvent};
use crate::store::signing_keys::{self, NewSigningKey, RemovedKey, SigningKey, SigningKeyStatus};
use crate::store::{OrgScope, StoreError};

pub const RETIRED_KEY_GRACE: Duration = Duration::minutes(5);
pub const KEY_SET_MAX_AGE: StdDuration = StdDuration::from_secs(60);
pub const SECRET_TIMEOUT: StdDuration = StdDuration::from_secs(5);
pub const SIGNER_RETRY_PAUSE: StdDuration = StdDuration::from_secs(1);
const MISSING_KID_RELOAD: StdDuration = StdDuration::from_secs(1);
const SIGNING_KEY_LOCK: i64 = 0x6861_696c_5f6b_6579;
const SYSTEM_ACTOR: &str = "system";
const ROTATED_ACTION: &str = "signing_key_rotated";
const ROTATION_REQUESTED_ACTION: &str = "signing_key_rotation_requested";
const PURGED_ACTION: &str = "signing_keys_purged";

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("cannot read the private part of signing key {kid} from the secret store: {source}")]
    Secret {
        kid: String,
        #[source]
        source: SecretError,
    },
    #[error("the secret store did not answer within {} seconds", SECRET_TIMEOUT.as_secs())]
    SecretTimeout,
    #[error("cannot store a new signing key in the secret store: {0}")]
    StoreSecret(#[source] SecretError),
    #[error("signing key {kid} is corrupt or does not match its public key")]
    Corrupt { kid: String },
    #[error("cannot generate a signing key")]
    Generate,
    #[error("no active signing key exists")]
    NoActiveKey,
    #[error("the private part of active signing key {kid} cannot be used")]
    Unusable { kid: String },
    #[error("the signing key task stopped unexpectedly")]
    Task,
}

impl From<sqlx::Error> for KeyError {
    fn from(error: sqlx::Error) -> KeyError {
        KeyError::Store(error.into())
    }
}

async fn bounded<T>(
    operation: impl Future<Output = Result<T, SecretError>>,
) -> Result<Result<T, SecretError>, KeyError> {
    tokio::time::timeout(SECRET_TIMEOUT, operation)
        .await
        .map_err(|_| KeyError::SecretTimeout)
}

pub struct Signer {
    kid: String,
    pair: Ed25519KeyPair,
}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signer")
            .field("kid", &self.kid)
            .finish_non_exhaustive()
    }
}

impl Signer {
    fn from_pkcs8(kid: &str, pkcs8: &[u8], public_key: &[u8; 32]) -> Result<Signer, KeyError> {
        let corrupt = || KeyError::Corrupt {
            kid: kid.to_owned(),
        };
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|_| corrupt())?;
        if pair.public_key().as_ref() != public_key.as_slice() || thumbprint(public_key) != kid {
            return Err(corrupt());
        }
        Ok(Signer {
            kid: kid.to_owned(),
            pair,
        })
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    pub fn public_key(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.pair.sign(message).as_ref().to_vec()
    }
}

struct Candidate {
    kid: String,
    public_key: [u8; 32],
    pkcs8: Zeroizing<Vec<u8>>,
}

impl Candidate {
    fn generate() -> Result<Candidate, KeyError> {
        let document =
            Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| KeyError::Generate)?;
        let pkcs8 = Zeroizing::new(document.as_ref().to_vec());
        let pair = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|_| KeyError::Generate)?;
        let public_key: [u8; 32] = pair
            .public_key()
            .as_ref()
            .try_into()
            .map_err(|_| KeyError::Generate)?;
        Ok(Candidate {
            kid: thumbprint(&public_key),
            public_key,
            pkcs8,
        })
    }
}

pub fn thumbprint(public_key: &[u8; 32]) -> String {
    let jwk = format!(
        r#"{{"crv":"Ed25519","kty":"OKP","x":"{}"}}"#,
        URL_SAFE_NO_PAD.encode(public_key)
    );
    URL_SAFE_NO_PAD.encode(sha256(jwk.as_bytes()))
}

pub fn is_kid(text: &str) -> bool {
    text.len() == 43
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[derive(Debug, Clone, Copy)]
struct VerifyingKey {
    public_key: [u8; 32],
    valid_until: Option<OffsetDateTime>,
}

struct KeySet {
    active: Option<SigningKey>,
    verifying: HashMap<String, VerifyingKey>,
    loaded: Instant,
}

impl KeySet {
    fn is_fresh(&self) -> bool {
        self.loaded.elapsed() < KEY_SET_MAX_AGE
    }

    fn lookup(&self, kid: &str, now: OffsetDateTime) -> Option<[u8; 32]> {
        self.verifying
            .get(kid)
            .filter(|key| key.valid_until.is_none_or(|until| now < until))
            .map(|key| key.public_key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rotation {
    pub previous_kid: Option<String>,
    pub kid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purge {
    pub kid: String,
    pub removed: Vec<String>,
}

#[derive(Clone, Copy)]
enum Reason {
    Initial,
    Scheduled,
    Manual,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Reason::Initial => "initial",
            Reason::Scheduled => "scheduled",
            Reason::Manual => "manual",
        }
    }
}

enum Staged<T> {
    Done(T),
    Skipped,
}

#[derive(Default)]
struct SignerState {
    signer: Option<Arc<Signer>>,
    failed: Option<(String, Instant)>,
}

pub struct KeyRing {
    pool: PgPool,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn Clock>,
    rotation: Duration,
    access_ttl: Duration,
    current: RwLock<Option<Arc<KeySet>>>,
    reload_gate: tokio::sync::Mutex<Option<Instant>>,
    signer: Mutex<SignerState>,
    signer_gate: tokio::sync::Mutex<()>,
}

async fn lock(connection: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query("select pg_advisory_xact_lock($1)")
        .bind(SIGNING_KEY_LOCK)
        .execute(connection)
        .await?;
    Ok(())
}

fn rotated_event(rotation: &Rotation, reason: Reason) -> NewAuditEvent {
    NewAuditEvent {
        actor: SYSTEM_ACTOR.to_owned(),
        action: ROTATED_ACTION.to_owned(),
        target: Some(format!("signing_key:{}", rotation.kid)),
        details: json!({
            "kid": rotation.kid,
            "previous_kid": rotation.previous_kid,
            "reason": reason.as_str(),
        }),
    }
}

pub async fn request_rotation(
    pool: &PgPool,
    scope: &OrgScope,
    now: OffsetDateTime,
    actor: &str,
) -> Result<Option<String>, StoreError> {
    let mut tx = pool.begin().await?;
    lock(&mut tx).await?;
    let Some(key) = signing_keys::request_rotation(&mut *tx, scope, now).await? else {
        tx.rollback().await?;
        return Ok(None);
    };
    audit::append(
        &mut *tx,
        scope,
        &NewAuditEvent {
            actor: actor.to_owned(),
            action: ROTATION_REQUESTED_ACTION.to_owned(),
            target: Some(format!("signing_key:{}", key.kid)),
            details: json!({ "kid": key.kid }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Some(key.kid))
}

impl KeyRing {
    pub fn new(
        pool: PgPool,
        secrets: Arc<dyn SecretStore>,
        clock: Arc<dyn Clock>,
        rotation: Duration,
        access_ttl: Duration,
    ) -> KeyRing {
        KeyRing {
            pool,
            secrets,
            clock,
            rotation,
            access_ttl,
            current: RwLock::new(None),
            reload_gate: tokio::sync::Mutex::new(None),
            signer: Mutex::new(SignerState::default()),
            signer_gate: tokio::sync::Mutex::new(()),
        }
    }

    fn snapshot(&self) -> Option<Arc<KeySet>> {
        self.current
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn open(&self, scope: &OrgScope, key: &SigningKey) -> Result<Signer, KeyError> {
        let reference = SecretRef::from_str(&key.secret_ref).map_err(|_| KeyError::Corrupt {
            kid: key.kid.clone(),
        })?;
        let pkcs8 = bounded(self.secrets.get(scope, PURPOSE_SIGNING_KEY, &reference))
            .await?
            .map_err(|source| KeyError::Secret {
                kid: key.kid.clone(),
                source,
            })?;
        Signer::from_pkcs8(&key.kid, &pkcs8, &key.public_key)
    }

    async fn load(&self, scope: &OrgScope) -> Result<Arc<KeySet>, KeyError> {
        let keys = signing_keys::verifying(&self.pool, scope, self.clock.now()).await?;
        let mut active = None;
        let mut verifying = HashMap::with_capacity(keys.len());
        for key in keys {
            if thumbprint(&key.public_key) != key.kid {
                return Err(KeyError::Corrupt { kid: key.kid });
            }
            verifying.insert(
                key.kid.clone(),
                VerifyingKey {
                    public_key: key.public_key,
                    valid_until: key.delete_after,
                },
            );
            if key.status == SigningKeyStatus::Active {
                active = Some(key);
            }
        }
        let set = Arc::new(KeySet {
            active,
            verifying,
            loaded: Instant::now(),
        });
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = Some(set.clone());
        Ok(set)
    }

    fn signer_state(&self) -> std::sync::MutexGuard<'_, SignerState> {
        self.signer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cached_signer(&self, kid: &str) -> Option<Arc<Signer>> {
        self.signer_state()
            .signer
            .clone()
            .filter(|signer| signer.kid == kid)
    }

    fn fallback(&self, set: &KeySet, error: KeyError) -> Result<Arc<Signer>, KeyError> {
        let previous = self.signer_state().signer.clone();
        match previous.filter(|signer| set.lookup(&signer.kid, self.clock.now()).is_some()) {
            Some(previous) => {
                tracing::warn!(
                    kid = %previous.kid,
                    %error,
                    "the active signing key cannot be opened; signing with the previous key"
                );
                Ok(previous)
            }
            None => Err(error),
        }
    }

    async fn open_active(&self, scope: &OrgScope, set: &KeySet) -> Result<Arc<Signer>, KeyError> {
        let active = set.active.as_ref().ok_or(KeyError::NoActiveKey)?;
        if let Some(signer) = self.cached_signer(&active.kid) {
            return Ok(signer);
        }
        let _gate = self.signer_gate.lock().await;
        if let Some(signer) = self.cached_signer(&active.kid) {
            return Ok(signer);
        }
        let recently_failed = self
            .signer_state()
            .failed
            .as_ref()
            .is_some_and(|(kid, at)| *kid == active.kid && at.elapsed() < SIGNER_RETRY_PAUSE);
        if recently_failed {
            let error = KeyError::Unusable {
                kid: active.kid.clone(),
            };
            return self.fallback(set, error);
        }
        match self.open(scope, active).await {
            Ok(opened) => {
                let opened = Arc::new(opened);
                *self.signer_state() = SignerState {
                    signer: Some(opened.clone()),
                    failed: None,
                };
                Ok(opened)
            }
            Err(error) => {
                tracing::error!(
                    kid = %active.kid,
                    %error,
                    "cannot open the active signing key"
                );
                self.signer_state().failed = Some((active.kid.clone(), Instant::now()));
                self.fallback(set, error)
            }
        }
    }

    async fn reload(&self, scope: &OrgScope) -> Result<Arc<KeySet>, KeyError> {
        let mut gate = self.reload_gate.lock().await;
        let set = self.load(scope).await?;
        *gate = Some(Instant::now());
        Ok(set)
    }

    async fn fresh(&self, scope: &OrgScope) -> Result<Arc<KeySet>, KeyError> {
        if let Some(set) = self.snapshot().filter(|set| set.is_fresh()) {
            return Ok(set);
        }
        let mut gate = self.reload_gate.lock().await;
        if let Some(set) = self.snapshot().filter(|set| set.is_fresh()) {
            return Ok(set);
        }
        let set = self.load(scope).await?;
        *gate = Some(Instant::now());
        Ok(set)
    }

    async fn reload_after_miss(&self, scope: &OrgScope) -> Result<Arc<KeySet>, KeyError> {
        let mut gate = self.reload_gate.lock().await;
        if let Some(last) = *gate
            && last.elapsed() < MISSING_KID_RELOAD
            && let Some(set) = self.snapshot()
        {
            return Ok(set);
        }
        let set = self.load(scope).await?;
        *gate = Some(Instant::now());
        Ok(set)
    }

    pub async fn prepare(self: &Arc<Self>, scope: &OrgScope) -> Result<(), KeyError> {
        self.ensure_active(scope).await?;
        let set = self.reload(scope).await?;
        self.open_active(scope, &set).await.map(drop)
    }

    pub async fn signer(self: &Arc<Self>, scope: &OrgScope) -> Result<Arc<Signer>, KeyError> {
        let set = self.fresh(scope).await?;
        if set.active.is_some() {
            return self.open_active(scope, &set).await;
        }
        self.ensure_active(scope).await?;
        let set = self.reload(scope).await?;
        self.open_active(scope, &set).await
    }

    pub async fn verifying_key(
        &self,
        scope: &OrgScope,
        kid: &str,
    ) -> Result<Option<[u8; 32]>, KeyError> {
        let now = self.clock.now();
        let set = self.fresh(scope).await?;
        if let Some(public_key) = set.lookup(kid, now) {
            return Ok(Some(public_key));
        }
        if set.verifying.contains_key(kid) {
            return Ok(None);
        }
        Ok(self.reload_after_miss(scope).await?.lookup(kid, now))
    }

    async fn detached<T, F, W>(self: &Arc<Self>, scope: &OrgScope, work: W) -> Result<T, KeyError>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, KeyError>> + Send + 'static,
        W: FnOnce(Arc<KeyRing>, OrgScope) -> F,
    {
        tokio::spawn(work(Arc::clone(self), scope.clone()))
            .await
            .map_err(|_| KeyError::Task)?
    }

    async fn delete_secret(&self, scope: &OrgScope, reference: &SecretRef, kid: Option<&str>) {
        let deleted = bounded(self.secrets.delete(scope, PURPOSE_SIGNING_KEY, reference)).await;
        let failure = match deleted {
            Ok(Ok(())) | Ok(Err(SecretError::NotFound)) => return,
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
        };
        tracing::warn!(
            kid = ?kid,
            secret_ref = %reference,
            error = %failure,
            "cannot delete the private part of a signing key"
        );
    }

    async fn stage(&self, scope: &OrgScope) -> Result<(Candidate, SecretRef), KeyError> {
        let candidate = Candidate::generate()?;
        let reference = bounded(
            self.secrets
                .put(scope, PURPOSE_SIGNING_KEY, &candidate.pkcs8),
        )
        .await?
        .map_err(KeyError::StoreSecret)?;
        Ok((candidate, reference))
    }

    async fn staged<T>(
        &self,
        scope: &OrgScope,
        reference: &SecretRef,
        tx: sqlx::Transaction<'static, sqlx::Postgres>,
        outcome: Result<Staged<T>, KeyError>,
    ) -> Result<Option<T>, KeyError> {
        match outcome {
            Ok(Staged::Done(value)) => match tx.commit().await {
                Ok(()) => Ok(Some(value)),
                Err(error) => {
                    tracing::warn!(
                        secret_ref = %reference,
                        "the outcome of a signing key change is unknown; its private part is kept"
                    );
                    Err(error.into())
                }
            },
            Ok(Staged::Skipped) => {
                let rolled_back = tx.rollback().await;
                self.delete_secret(scope, reference, None).await;
                rolled_back.map(|()| None).map_err(KeyError::from)
            }
            Err(error) => {
                drop(tx);
                self.delete_secret(scope, reference, None).await;
                Err(error)
            }
        }
    }

    pub async fn ensure_active(
        self: &Arc<Self>,
        scope: &OrgScope,
    ) -> Result<Option<Rotation>, KeyError> {
        if signing_keys::active(&self.pool, scope).await?.is_some() {
            return Ok(None);
        }
        self.detached(scope, |ring, scope| async move {
            ring.create_first(&scope).await
        })
        .await
    }

    async fn create_first(&self, scope: &OrgScope) -> Result<Option<Rotation>, KeyError> {
        let (candidate, reference) = self.stage(scope).await?;
        let mut tx = self.pool.begin().await?;
        let outcome = async {
            lock(&mut tx).await?;
            if signing_keys::active(&mut *tx, scope).await?.is_some() {
                return Ok(Staged::Skipped);
            }
            let rotation = self
                .insert(
                    &mut tx,
                    scope,
                    &candidate,
                    &reference,
                    None,
                    Reason::Initial,
                )
                .await?;
            Ok(Staged::Done(rotation))
        }
        .await;
        let rotation = self.staged(scope, &reference, tx, outcome).await?;
        self.announce(scope, rotation.as_ref()).await?;
        Ok(rotation)
    }

    pub async fn rotate_if_due(
        self: &Arc<Self>,
        scope: &OrgScope,
    ) -> Result<Option<Rotation>, KeyError> {
        let Some(active) = signing_keys::active(&self.pool, scope).await? else {
            return self.ensure_active(scope).await;
        };
        if active.retire_after > self.clock.now() {
            return Ok(None);
        }
        self.detached(scope, move |ring, scope| async move {
            ring.rotate_from(&scope, &active.kid, Reason::Scheduled)
                .await
        })
        .await
    }

    pub async fn rotate_now(self: &Arc<Self>, scope: &OrgScope) -> Result<Rotation, KeyError> {
        let Some(active) = signing_keys::active(&self.pool, scope).await? else {
            return self
                .ensure_active(scope)
                .await?
                .ok_or(KeyError::NoActiveKey);
        };
        self.detached(scope, move |ring, scope| async move {
            ring.rotate_from(&scope, &active.kid, Reason::Manual).await
        })
        .await?
        .ok_or(KeyError::NoActiveKey)
    }

    async fn rotate_from(
        &self,
        scope: &OrgScope,
        observed: &str,
        reason: Reason,
    ) -> Result<Option<Rotation>, KeyError> {
        let (candidate, reference) = self.stage(scope).await?;
        let mut tx = self.pool.begin().await?;
        let outcome = async {
            lock(&mut tx).await?;
            let current = signing_keys::active(&mut *tx, scope).await?;
            let Some(current) = current.filter(|current| current.kid == observed) else {
                return Ok(Staged::Skipped);
            };
            let now = self.clock.now();
            if matches!(reason, Reason::Scheduled) && current.retire_after > now {
                return Ok(Staged::Skipped);
            }
            let delete_after = now + self.access_ttl + RETIRED_KEY_GRACE;
            signing_keys::retire(&mut *tx, scope, &current.kid, now, delete_after).await?;
            let rotation = self
                .insert(
                    &mut tx,
                    scope,
                    &candidate,
                    &reference,
                    Some(current.kid),
                    reason,
                )
                .await?;
            Ok(Staged::Done(rotation))
        }
        .await;
        let rotation = self.staged(scope, &reference, tx, outcome).await?;
        self.announce(scope, rotation.as_ref()).await?;
        Ok(rotation)
    }

    pub async fn purge_previous(
        self: &Arc<Self>,
        scope: &OrgScope,
        actor: &str,
    ) -> Result<Purge, KeyError> {
        let actor = actor.to_owned();
        self.detached(scope, move |ring, scope| async move {
            ring.replace_all(&scope, &actor).await
        })
        .await
    }

    async fn replace_all(&self, scope: &OrgScope, actor: &str) -> Result<Purge, KeyError> {
        let (candidate, reference) = self.stage(scope).await?;
        let mut tx = self.pool.begin().await?;
        let outcome = async {
            lock(&mut tx).await?;
            let now = self.clock.now();
            let previous = signing_keys::active(&mut *tx, scope).await?;
            if let Some(previous) = &previous {
                signing_keys::retire(&mut *tx, scope, &previous.kid, now, now).await?;
            }
            let removed = signing_keys::delete_retired(&mut *tx, scope).await?;
            let rotation = self
                .insert(
                    &mut tx,
                    scope,
                    &candidate,
                    &reference,
                    previous.map(|key| key.kid),
                    Reason::Manual,
                )
                .await?;
            let kids: Vec<&str> = removed.iter().map(|key| key.kid.as_str()).collect();
            audit::append(
                &mut *tx,
                scope,
                &NewAuditEvent {
                    actor: actor.to_owned(),
                    action: PURGED_ACTION.to_owned(),
                    target: Some(format!("signing_key:{}", rotation.kid)),
                    details: json!({ "kid": rotation.kid, "removed": kids }),
                },
            )
            .await?;
            Ok(Staged::Done((rotation, removed)))
        }
        .await;
        let Some((rotation, removed)) = self.staged(scope, &reference, tx, outcome).await? else {
            return Err(KeyError::NoActiveKey);
        };
        self.delete_removed(scope, &removed).await;
        self.announce(scope, Some(&rotation)).await?;
        Ok(Purge {
            kid: rotation.kid,
            removed: removed.into_iter().map(|key| key.kid).collect(),
        })
    }

    async fn announce(
        &self,
        scope: &OrgScope,
        rotation: Option<&Rotation>,
    ) -> Result<(), KeyError> {
        if let Some(rotation) = rotation {
            tracing::info!(
                kid = %rotation.kid,
                previous_kid = ?rotation.previous_kid,
                "signing key activated"
            );
            self.reload(scope).await?;
        }
        Ok(())
    }

    async fn insert(
        &self,
        connection: &mut PgConnection,
        scope: &OrgScope,
        candidate: &Candidate,
        reference: &SecretRef,
        previous_kid: Option<String>,
        reason: Reason,
    ) -> Result<Rotation, KeyError> {
        let now = self.clock.now();
        signing_keys::insert_active(
            &mut *connection,
            scope,
            &NewSigningKey {
                kid: candidate.kid.clone(),
                public_key: candidate.public_key,
                secret_ref: reference.to_string(),
                created_at: now,
                retire_after: now + self.rotation,
            },
        )
        .await?;
        let rotation = Rotation {
            previous_kid,
            kid: candidate.kid.clone(),
        };
        audit::append(&mut *connection, scope, &rotated_event(&rotation, reason)).await?;
        Ok(rotation)
    }

    async fn delete_removed(&self, scope: &OrgScope, removed: &[RemovedKey]) {
        for key in removed {
            match SecretRef::from_str(&key.secret_ref) {
                Ok(reference) => self.delete_secret(scope, &reference, Some(&key.kid)).await,
                Err(_) => tracing::warn!(
                    kid = %key.kid,
                    "a removed signing key had a malformed secret reference"
                ),
            }
            tracing::info!(kid = %key.kid, "signing key removed");
        }
    }

    pub async fn purge(&self, scope: &OrgScope) -> Result<usize, KeyError> {
        let removed = signing_keys::delete_expired(&self.pool, scope, self.clock.now()).await?;
        self.delete_removed(scope, &removed).await;
        if !removed.is_empty() {
            self.reload(scope).await?;
        }
        Ok(removed.len())
    }
}

#[cfg(test)]
pub(crate) fn test_signer() -> Signer {
    let candidate = Candidate::generate().unwrap();
    Signer::from_pkcs8(&candidate.kid, &candidate.pkcs8, &candidate.public_key).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kid_is_the_rfc_7638_thumbprint_and_debug_hides_the_private_key() {
        let signer = test_signer();
        let public_key: [u8; 32] = signer.public_key().try_into().unwrap();
        assert_eq!(signer.kid(), thumbprint(&public_key));
        assert!(is_kid(signer.kid()));
        let printed = format!("{signer:?}");
        assert!(printed.contains(signer.kid()));
        assert!(!printed.contains(&URL_SAFE_NO_PAD.encode(public_key)));
    }

    #[test]
    fn rfc_8037_example_key_has_the_published_thumbprint() {
        let x = URL_SAFE_NO_PAD
            .decode("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo")
            .unwrap();
        let public_key: [u8; 32] = x.try_into().unwrap();
        assert_eq!(
            thumbprint(&public_key),
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k"
        );
    }

    #[test]
    fn a_private_key_for_another_public_key_is_rejected() {
        let first = Candidate::generate().unwrap();
        let second = Candidate::generate().unwrap();
        let error = Signer::from_pkcs8(&second.kid, &first.pkcs8, &second.public_key).unwrap_err();
        assert!(matches!(error, KeyError::Corrupt { .. }));
    }
}
