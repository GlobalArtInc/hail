use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration as StdDuration, Instant};

use hail_proto::Secret;
use hail_proto::auth::{
    AuthorizationCodeGrant, ClientId, RefreshTokenGrant, TokenResponse, TokenType,
};
use hail_proto::client::ClientInfo;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use tokio::sync::OnceCell;
use uuid::Uuid;

use super::TokenSettings;
use super::clock::Clock;
use super::codes::{self, CodeError, CodeGrant, CodeParams, CodeRejection, ExchangeError};
use super::jwt::{self, AUDIENCE, AccessClaims, EncodeError, Rejection, VerifiedAccess};
use super::keys::{KeyError, KeyRing, Purge, Rotation, Signer};
use super::metrics::{GRANT_AUTHORIZATION_CODE, GRANT_REFRESH_TOKEN, TokenMetrics};
use super::opaque::{self, RandomError};
use crate::profile;
use crate::secrets::{SecretError, SecretStore};
use crate::store::audit::{self, NewAuditEvent};
use crate::store::devices::{self, DeviceStatus, NewDevice};
use crate::store::refresh_families::{self, RotateOutcome};
use crate::store::sessions::{self, NewSession, Session};
use crate::store::users::{self, UserStatus};
use crate::store::{OrgScope, StoreError, authorization_codes};

const TOUCH_INTERVAL: StdDuration = StdDuration::from_secs(60);
const MAX_TOUCH_ENTRIES: usize = 100_000;
const CODE_RETENTION: Duration = Duration::hours(1);
pub const ROTATED_TOKEN_MARGIN: Duration = Duration::days(1);
const CLEANUP_LOCK: i64 = 0x6861_696c_5f67_6321;
pub const CLEANUP_INTERVAL: StdDuration = StdDuration::from_secs(600);

#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Keys(#[from] KeyError),
    #[error(transparent)]
    Random(#[from] RandomError),
    #[error(transparent)]
    Encode(#[from] EncodeError),
}

impl TokenError {
    pub fn is_unavailable(&self) -> bool {
        matches!(
            self,
            TokenError::Store(StoreError::Unavailable(_))
                | TokenError::Keys(
                    KeyError::Store(StoreError::Unavailable(_))
                        | KeyError::SecretTimeout
                        | KeyError::Unusable { .. }
                        | KeyError::Secret {
                            source: SecretError::Database(_),
                            ..
                        }
                )
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error("the grant was rejected ({0})")]
    Rejected(&'static str),
    #[error("the Hail-Client header is required for this client")]
    MissingClientInfo,
    #[error(transparent)]
    Failed(#[from] TokenError),
}

impl From<sqlx::Error> for TokenError {
    fn from(error: sqlx::Error) -> TokenError {
        TokenError::Store(error.into())
    }
}

impl From<sqlx::Error> for GrantError {
    fn from(error: sqlx::Error) -> GrantError {
        GrantError::Failed(error.into())
    }
}

impl From<StoreError> for GrantError {
    fn from(error: StoreError) -> GrantError {
        GrantError::Failed(error.into())
    }
}

impl From<KeyError> for GrantError {
    fn from(error: KeyError) -> GrantError {
        GrantError::Failed(error.into())
    }
}

impl From<RandomError> for GrantError {
    fn from(error: RandomError) -> GrantError {
        GrantError::Failed(error.into())
    }
}

impl From<EncodeError> for GrantError {
    fn from(error: EncodeError) -> GrantError {
        GrantError::Failed(error.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessRejection {
    Token(Rejection),
    Session,
    User,
    Device,
}

impl AccessRejection {
    pub fn label(self) -> &'static str {
        match self {
            AccessRejection::Token(rejection) => rejection.label(),
            AccessRejection::Session => "session",
            AccessRejection::User => "user",
            AccessRejection::Device => "device",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AccessError {
    #[error("the access token was rejected ({})", .0.label())]
    Rejected(AccessRejection),
    #[error(transparent)]
    Failed(#[from] TokenError),
}

impl From<Rejection> for AccessError {
    fn from(rejection: Rejection) -> AccessError {
        AccessError::Rejected(AccessRejection::Token(rejection))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedTokens {
    pub access_token: Secret,
    pub refresh_token: Secret,
    pub expires_in: u64,
    pub device_id: Option<Uuid>,
}

impl IssuedTokens {
    pub fn into_response(self) -> TokenResponse {
        TokenResponse {
            access_token: self.access_token,
            token_type: TokenType::Bearer,
            expires_in: self.expires_in,
            refresh_token: self.refresh_token,
            device_id: self.device_id.map(|id| id.to_string()),
            scope: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedSession {
    pub scope: OrgScope,
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub device_id: Option<Uuid>,
    pub client_id: ClientId,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cleanup {
    pub ran: bool,
    pub refresh_tokens: u64,
    pub codes: u64,
    pub keys: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevokeOutcome {
    Revoked,
    AlreadyRevoked,
    Unknown,
    ClientMismatch,
}

impl RevokeOutcome {
    pub fn label(self) -> &'static str {
        match self {
            RevokeOutcome::Revoked => "revoked",
            RevokeOutcome::AlreadyRevoked => "already_revoked",
            RevokeOutcome::Unknown => "unknown_token",
            RevokeOutcome::ClientMismatch => "client_mismatch",
        }
    }
}

struct Touch {
    at: Instant,
    app_version: String,
    core_version: String,
}

#[derive(Default)]
struct DeviceTouches {
    entries: Mutex<HashMap<Uuid, Touch>>,
}

impl DeviceTouches {
    fn due(&self, device_id: Uuid, info: &ClientInfo, now: Instant) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(touch) = entries.get(&device_id)
            && now.duration_since(touch.at) < TOUCH_INTERVAL
            && touch.app_version == info.version
            && touch.core_version == info.core
        {
            return false;
        }
        if entries.len() >= MAX_TOUCH_ENTRIES && !entries.contains_key(&device_id) {
            entries.retain(|_, touch| now.duration_since(touch.at) < TOUCH_INTERVAL);
            if entries.len() >= MAX_TOUCH_ENTRIES {
                entries.clear();
            }
        }
        entries.insert(
            device_id,
            Touch {
                at: now,
                app_version: info.version.clone(),
                core_version: info.core.clone(),
            },
        );
        true
    }
}

struct Inner {
    pool: PgPool,
    settings: TokenSettings,
    clock: Arc<dyn Clock>,
    keys: Arc<KeyRing>,
    metrics: Arc<TokenMetrics>,
    scope: OnceCell<OrgScope>,
    touches: DeviceTouches,
}

#[derive(Clone)]
pub struct TokenService {
    inner: Arc<Inner>,
}

fn session_event(action: &str, session: &Session, details: Value) -> NewAuditEvent {
    NewAuditEvent {
        actor: format!("user:{}", session.user_id),
        action: action.to_owned(),
        target: Some(format!("session:{}", session.id)),
        details,
    }
}

impl TokenService {
    pub fn new(
        pool: PgPool,
        settings: TokenSettings,
        clock: Arc<dyn Clock>,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<TokenService, prometheus::Error> {
        let keys = Arc::new(KeyRing::new(
            pool.clone(),
            secrets,
            clock.clone(),
            settings.signing_key_rotation,
            settings.access_ttl,
        ));
        Ok(TokenService {
            inner: Arc::new(Inner {
                pool,
                settings,
                clock,
                keys,
                metrics: Arc::new(TokenMetrics::new()?),
                scope: OnceCell::new(),
                touches: DeviceTouches::default(),
            }),
        })
    }

    pub fn pool(&self) -> &PgPool {
        &self.inner.pool
    }

    pub fn settings(&self) -> &TokenSettings {
        &self.inner.settings
    }

    pub fn metrics(&self) -> Arc<TokenMetrics> {
        self.inner.metrics.clone()
    }

    pub fn now(&self) -> OffsetDateTime {
        self.inner.clock.now()
    }

    fn expires_in(&self) -> u64 {
        u64::try_from(self.inner.settings.access_ttl.whole_seconds()).unwrap_or(0)
    }

    pub async fn scope(&self) -> Result<OrgScope, StoreError> {
        self.inner
            .scope
            .get_or_try_init(|| OrgScope::single(&self.inner.pool))
            .await
            .cloned()
    }

    async fn scope_if_any(&self) -> Result<Option<OrgScope>, StoreError> {
        match self.scope().await {
            Ok(scope) => Ok(Some(scope)),
            Err(StoreError::NoOrganisation) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn count_rotation(&self, rotation: Option<Rotation>) -> Option<Rotation> {
        if rotation.is_some() {
            self.inner.metrics.key_rotated();
        }
        rotation
    }

    pub async fn prepare(&self) -> Result<(), TokenError> {
        let Some(scope) = self.scope_if_any().await? else {
            tracing::info!("no organisation exists yet; the signing key is created on first use");
            return Ok(());
        };
        let rotation = self.inner.keys.rotate_if_due(&scope).await?;
        self.count_rotation(rotation);
        self.inner.keys.prepare(&scope).await?;
        Ok(())
    }

    pub async fn maintain(&self) -> Result<(), TokenError> {
        let Some(scope) = self.scope_if_any().await? else {
            return Ok(());
        };
        let rotation = self.inner.keys.rotate_if_due(&scope).await?;
        self.count_rotation(rotation);
        self.inner.keys.signer(&scope).await?;
        Ok(())
    }

    pub async fn clean_up(&self) -> Result<Cleanup, TokenError> {
        let Some(scope) = self.scope_if_any().await? else {
            return Ok(Cleanup::default());
        };
        let now = self.now();
        let mut tx = self.inner.pool.begin().await?;
        let locked: bool = sqlx::query_scalar("select pg_try_advisory_xact_lock($1)")
            .bind(CLEANUP_LOCK)
            .fetch_one(&mut *tx)
            .await?;
        if !locked {
            tx.rollback().await?;
            return Ok(Cleanup::default());
        }
        let rotated_before = now - self.inner.settings.refresh_ttl - ROTATED_TOKEN_MARGIN;
        let refresh_tokens =
            refresh_families::delete_rotated_before(&mut *tx, &scope, rotated_before).await?;
        let codes =
            authorization_codes::delete_expired(&mut *tx, &scope, now - CODE_RETENTION).await?;
        tx.commit().await?;
        let keys = self.inner.keys.purge(&scope).await?;
        Ok(Cleanup {
            ran: true,
            refresh_tokens,
            codes,
            keys,
        })
    }

    pub async fn purge_signing_keys(&self, actor: &str) -> Result<Purge, TokenError> {
        let scope = self.scope().await?;
        let purge = self.inner.keys.purge_previous(&scope, actor).await?;
        self.inner.metrics.key_rotated();
        Ok(purge)
    }

    pub async fn rotate_signing_key(&self) -> Result<Rotation, TokenError> {
        let scope = self.scope().await?;
        let rotation = self.inner.keys.rotate_now(&scope).await?;
        self.inner.metrics.key_rotated();
        Ok(rotation)
    }

    pub async fn issue_code(&self, params: &CodeParams) -> Result<Secret, CodeError> {
        let scope = self.scope().await?;
        codes::issue(&self.inner.pool, &scope, self.now(), params).await
    }

    fn sign_access(
        &self,
        signer: &Signer,
        now: OffsetDateTime,
        session: &Session,
    ) -> Result<Secret, EncodeError> {
        let issued_at = now.unix_timestamp();
        let claims = AccessClaims {
            iss: self.inner.settings.issuer.clone(),
            sub: session.user_id.to_string(),
            aud: AUDIENCE.to_owned(),
            exp: issued_at + self.inner.settings.access_ttl.whole_seconds(),
            iat: issued_at,
            jti: Uuid::now_v7().to_string(),
            sid: session.id.to_string(),
            client_id: session.client_id.clone(),
            did: session.device_id.map(|id| id.to_string()),
        };
        jwt::encode(signer, &claims)
    }

    fn first_window(&self, policy_lifetime: Option<Duration>) -> Duration {
        self.inner
            .settings
            .refresh_ttl
            .min(self.lifetime(policy_lifetime))
    }

    fn lifetime(&self, policy_lifetime: Option<Duration>) -> Duration {
        let configured = self.inner.settings.session_lifetime;
        policy_lifetime.map_or(configured, |lifetime| lifetime.min(configured))
    }

    fn sliding_expiry(
        &self,
        created_at: OffsetDateTime,
        lifetime_end: Option<OffsetDateTime>,
        now: OffsetDateTime,
    ) -> OffsetDateTime {
        let configured = created_at + self.inner.settings.session_lifetime;
        let deadline = lifetime_end.map_or(configured, |end| end.min(configured));
        (now + self.inner.settings.refresh_ttl).min(deadline)
    }

    async fn touch_after_grant(&self, scope: &OrgScope, device_id: Uuid, info: &ClientInfo) {
        match self.touch_device(scope, device_id, info).await {
            Ok(()) => {}
            Err(StoreError::NotFound) => {
                tracing::debug!(%device_id, "the device was revoked before its activity was recorded");
            }
            Err(error) => {
                tracing::warn!(%device_id, %error, "cannot record device activity after a token grant");
            }
        }
    }

    pub async fn exchange_code(
        &self,
        grant: &AuthorizationCodeGrant,
        client: Option<&ClientInfo>,
    ) -> Result<IssuedTokens, GrantError> {
        let Some(scope) = self.scope_if_any().await? else {
            return Err(GrantError::Rejected(CodeRejection::Unknown.label()));
        };
        if grant.client_id.has_device() && client.is_none() {
            return Err(GrantError::MissingClientInfo);
        }
        let signer = self.inner.keys.signer(&scope).await?;
        let now = self.now();
        let mut tx = self.inner.pool.begin().await?;
        let exchanged = codes::exchange(
            &mut tx,
            &scope,
            now,
            &grant.client_id,
            &grant.code,
            &grant.code_verifier,
            grant.redirect_uri.as_deref(),
        )
        .await;
        let code = match exchanged {
            Ok(code) => code,
            Err(ExchangeError::Rejected(rejection)) => {
                if rejection.keeps_changes() {
                    tx.commit().await?;
                } else {
                    tx.rollback().await?;
                }
                if rejection == CodeRejection::Reused {
                    self.inner.metrics.reuse(GRANT_AUTHORIZATION_CODE);
                }
                return Err(GrantError::Rejected(rejection.label()));
            }
            Err(ExchangeError::Store(error)) => return Err(error.into()),
        };
        let user_active = users::find_by_id(&mut *tx, &scope, code.user_id)
            .await?
            .is_some_and(|user| user.status == UserStatus::Active);
        if !user_active {
            tx.commit().await?;
            return Err(GrantError::Rejected("user_inactive"));
        }
        let device_id = match client.filter(|_| code.client_id.has_device()) {
            Some(info) => Some(self.resolve_device(&mut tx, &scope, &code, info).await?),
            None => None,
        };
        let replaced: Vec<String> = match device_id {
            Some(device_id) => sessions::live_for_device(&mut *tx, &scope, device_id)
                .await?
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
            None => Vec::new(),
        };
        let policy_lifetime = profile::session_lifetime(&mut *tx, &scope, code.user_id).await?;
        let new_session = NewSession {
            user_id: code.user_id,
            device_id,
            client_id: code.client_id.as_str().to_owned(),
            expires_at: now + self.first_window(policy_lifetime),
        };
        let session = match sessions::create_at(&mut *tx, &scope, &new_session, now).await {
            Ok(session) => session,
            Err(StoreError::Inactive) => {
                tx.rollback().await?;
                return Err(GrantError::Rejected("inactive"));
            }
            Err(error) => return Err(error.into()),
        };
        if policy_lifetime.is_some() {
            let ends_at = session.created_at + self.lifetime(policy_lifetime);
            sessions::end_lifetime_at(&mut *tx, &scope, session.id, ends_at).await?;
        }
        if !replaced.is_empty() {
            let details = json!({
                "device_id": session.device_id.map(|id| id.to_string()),
                "replaced_sessions": replaced,
            });
            audit::append(
                &mut *tx,
                &scope,
                &session_event("device_session_replaced", &session, details),
            )
            .await?;
        }
        let (refresh_token, refresh_hash) = opaque::generate()?;
        refresh_families::create(&mut *tx, &scope, session.id, &refresh_hash).await?;
        authorization_codes::bind_session(&mut *tx, &scope, code.code_id, session.id).await?;
        let details = json!({
            "grant": GRANT_AUTHORIZATION_CODE,
            "client_id": session.client_id,
            "device_id": session.device_id.map(|id| id.to_string()),
        });
        audit::append(
            &mut *tx,
            &scope,
            &session_event("token_issued", &session, details),
        )
        .await?;
        let access_token = self.sign_access(&signer, now, &session)?;
        tx.commit().await?;
        if let (Some(device_id), Some(info)) = (device_id, client) {
            self.touch_after_grant(&scope, device_id, info).await;
        }
        self.inner.metrics.issued(GRANT_AUTHORIZATION_CODE);
        Ok(IssuedTokens {
            access_token,
            refresh_token,
            expires_in: self.expires_in(),
            device_id,
        })
    }

    async fn resolve_device(
        &self,
        connection: &mut PgConnection,
        scope: &OrgScope,
        code: &CodeGrant,
        info: &ClientInfo,
    ) -> Result<Uuid, GrantError> {
        if let Some(requested) = code.device_id
            && let Some(device) = devices::find(&mut *connection, scope, requested).await?
            && device.user_id == code.user_id
            && device.client_id == code.client_id.as_str()
            && device.status == DeviceStatus::Active
        {
            return Ok(device.id);
        }
        let device = devices::create(
            &mut *connection,
            scope,
            &NewDevice {
                user_id: code.user_id,
                client_id: code.client_id.as_str().to_owned(),
                platform: info.platform.as_str().to_owned(),
                app_version: info.version.clone(),
                core_version: info.core.clone(),
                model: None,
                os_version: None,
            },
        )
        .await?;
        Ok(device.id)
    }

    pub async fn refresh(
        &self,
        grant: &RefreshTokenGrant,
        client: Option<&ClientInfo>,
    ) -> Result<IssuedTokens, GrantError> {
        if !opaque::is_well_formed(grant.refresh_token.expose()) {
            return Err(GrantError::Rejected("refresh_unknown"));
        }
        let Some(scope) = self.scope_if_any().await? else {
            return Err(GrantError::Rejected("refresh_unknown"));
        };
        if grant.client_id.has_device() && client.is_none() {
            return Err(GrantError::MissingClientInfo);
        }
        let signer = self.inner.keys.signer(&scope).await?;
        let presented = opaque::hash(grant.refresh_token.expose());
        let (refresh_token, next) = opaque::generate()?;
        let now = self.now();
        let mut tx = self.inner.pool.begin().await?;
        let Some(family) = refresh_families::find_by_token(&mut *tx, &scope, &presented).await?
        else {
            return Err(GrantError::Rejected("refresh_unknown"));
        };
        let Some(session) = sessions::find(&mut *tx, &scope, family.session_id).await? else {
            return Err(GrantError::Rejected("refresh_unknown"));
        };
        if session.client_id != grant.client_id.as_str() {
            return Err(GrantError::Rejected("refresh_client_mismatch"));
        }
        match refresh_families::rotate(&mut *tx, &scope, &presented, &next).await? {
            RotateOutcome::Rotated { .. } => {}
            RotateOutcome::Unknown => return Err(GrantError::Rejected("refresh_unknown")),
            RotateOutcome::Revoked => return Err(GrantError::Rejected("refresh_revoked")),
            RotateOutcome::ReuseDetected { family_id } => {
                tx.commit().await?;
                self.inner.metrics.reuse(GRANT_REFRESH_TOKEN);
                let details = json!({
                    "client_id": session.client_id,
                    "device_id": session.device_id.map(|id| id.to_string()),
                    "family_id": family_id.to_string(),
                });
                let event = session_event("refresh_reuse_detected", &session, details);
                if let Err(error) = audit::append(&self.inner.pool, &scope, &event).await {
                    tracing::error!(
                        session_id = %session.id,
                        %error,
                        "the reused refresh token family is revoked but the audit event was not written"
                    );
                }
                tracing::warn!(
                    session_id = %session.id,
                    user_id = %session.user_id,
                    device_id = ?session.device_id,
                    "refresh token presented again; the session and its token family are revoked"
                );
                return Err(GrantError::Rejected("refresh_reused"));
            }
        }
        let Some(found) = sessions::authorization(&mut *tx, &scope, session.id).await? else {
            return Err(GrantError::Rejected("refresh_unknown"));
        };
        if !found.session.is_live(now) {
            return Err(GrantError::Rejected("refresh_expired"));
        }
        if !found.user_active || found.device_active == Some(false) {
            return Err(GrantError::Rejected("refresh_inactive"));
        }
        let lifetime_end = sessions::lifetime_end(&mut *tx, &scope, session.id).await?;
        let until = self.sliding_expiry(found.session.created_at, lifetime_end, now);
        sessions::extend(&mut *tx, &scope, session.id, until).await?;
        let details = json!({
            "grant": GRANT_REFRESH_TOKEN,
            "client_id": session.client_id,
            "device_id": session.device_id.map(|id| id.to_string()),
        });
        audit::append(
            &mut *tx,
            &scope,
            &session_event("token_refreshed", &session, details),
        )
        .await?;
        let access_token = self.sign_access(&signer, now, &session)?;
        tx.commit().await?;
        if let (Some(device_id), Some(info)) = (session.device_id, client) {
            self.touch_after_grant(&scope, device_id, info).await;
        }
        self.inner.metrics.issued(GRANT_REFRESH_TOKEN);
        Ok(IssuedTokens {
            access_token,
            refresh_token,
            expires_in: self.expires_in(),
            device_id: session.device_id,
        })
    }

    pub async fn revoke(
        &self,
        client_id: &ClientId,
        token: &Secret,
    ) -> Result<RevokeOutcome, TokenError> {
        if !opaque::is_well_formed(token.expose()) {
            return Ok(RevokeOutcome::Unknown);
        }
        let Some(scope) = self.scope_if_any().await? else {
            return Ok(RevokeOutcome::Unknown);
        };
        let hash = opaque::hash(token.expose());
        let mut tx = self.inner.pool.begin().await?;
        let Some(family) = refresh_families::find_by_token(&mut *tx, &scope, &hash).await? else {
            return Ok(RevokeOutcome::Unknown);
        };
        let Some(session) = sessions::find(&mut *tx, &scope, family.session_id).await? else {
            return Ok(RevokeOutcome::Unknown);
        };
        if session.client_id != client_id.as_str() {
            return Ok(RevokeOutcome::ClientMismatch);
        }
        if session.revoked_at.is_some() && family.revoked_at.is_some() {
            return Ok(RevokeOutcome::AlreadyRevoked);
        }
        sessions::revoke(&mut *tx, &scope, session.id).await?;
        let details = json!({
            "reason": "client_request",
            "client_id": session.client_id,
            "device_id": session.device_id.map(|id| id.to_string()),
        });
        audit::append(
            &mut *tx,
            &scope,
            &session_event("session_revoked", &session, details),
        )
        .await?;
        tx.commit().await?;
        self.inner.metrics.revoked();
        Ok(RevokeOutcome::Revoked)
    }

    pub async fn verify_access_token(
        &self,
        token: &str,
    ) -> Result<(OrgScope, VerifiedAccess), AccessError> {
        let unverified = jwt::parse(token)?;
        let Some(scope) = self.scope_if_any().await.map_err(TokenError::from)? else {
            return Err(Rejection::UnknownKey.into());
        };
        let public_key = self
            .inner
            .keys
            .verifying_key(&scope, unverified.kid())
            .await
            .map_err(TokenError::from)?
            .ok_or(Rejection::UnknownKey)?;
        let verified = unverified.verify(&public_key, &self.inner.settings.issuer, self.now())?;
        Ok((scope, verified))
    }

    pub async fn authorize(&self, token: &str) -> Result<AuthorizedSession, AccessError> {
        let (scope, verified) = self.verify_access_token(token).await?;
        let found = sessions::authorization(&self.inner.pool, &scope, verified.session_id)
            .await
            .map_err(TokenError::from)?
            .ok_or(AccessError::Rejected(AccessRejection::Session))?;
        let session = &found.session;
        let consistent = session.user_id == verified.user_id
            && session.device_id == verified.device_id
            && session.client_id == verified.client_id.as_str();
        if !consistent {
            return Err(Rejection::Claims.into());
        }
        if !session.is_live(self.now()) {
            return Err(AccessError::Rejected(AccessRejection::Session));
        }
        if !found.user_active {
            return Err(AccessError::Rejected(AccessRejection::User));
        }
        if session.device_id.is_some() && found.device_active != Some(true) {
            return Err(AccessError::Rejected(AccessRejection::Device));
        }
        Ok(AuthorizedSession {
            scope,
            user_id: session.user_id,
            session_id: session.id,
            device_id: session.device_id,
            client_id: verified.client_id,
        })
    }

    pub async fn touch_device(
        &self,
        scope: &OrgScope,
        device_id: Uuid,
        info: &ClientInfo,
    ) -> Result<(), StoreError> {
        if !self.inner.touches.due(device_id, info, Instant::now()) {
            return Ok(());
        }
        devices::touch(
            &self.inner.pool,
            scope,
            device_id,
            &info.version,
            &info.core,
        )
        .await
        .map(drop)
    }
}
