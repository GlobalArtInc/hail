mod attempt;
mod budget;
mod key;
mod lockout;
mod password;
mod session;
mod step;
pub mod text;

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration as StdDuration, Instant};

use hail_proto::Secret;
use hail_proto::auth::{ChallengeRequest, ChallengeStep};
use hail_proto::discovery::Flow;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::discovery::{AuthMethodPlugin, PluginRegistry};
use crate::passwords::{HashError, PasswordHasher, PasswordPolicy};
use crate::secrets::SecretStore;
use crate::store::auth_methods::{self, MethodRow};
use crate::store::signin_sessions::{self, NewSigninSession, SigninSession};
use crate::store::{OrgScope, StoreError, known_networks, signin_failures};
use crate::tokens::TokenService;
use crate::tokens::codes::{self, CodeError};
use budget::AuditBudget;

pub use attempt::{LockedSession, StepAttempt};
pub use budget::AUDITED_FAILURES_PER_MINUTE;
pub use key::{FailureKey, KEY_BYTES, KeyError, load_or_create as load_or_create_key};
pub use lockout::{
    DEFAULT_BASE, DEFAULT_KNOWN_NETWORK_TTL, DEFAULT_KNOWN_NETWORKS_PER_USER, DEFAULT_MAX,
    DEFAULT_NAME_THRESHOLD, DEFAULT_THRESHOLD, DEFAULT_WINDOW, LockoutPolicy, NetworkGroup,
};
pub use password::{CHANGE_PASSWORD, CREDENTIALS, PASSWORD_STEPS, challenge as password_challenge};
pub use session::{SESSION_BYTES, SESSION_LEN};
pub use step::{FieldSpec, InputKind, StepFailure, StepSpec, StepSpecError, validate_steps};

pub const SESSION_TTL: time::Duration = time::Duration::minutes(10);
pub const SESSION_MAX_AGE: time::Duration = time::Duration::minutes(30);
pub const MAX_FAILED_INPUTS: i32 = 5;
pub const MAX_USERNAME_BYTES: usize = 320;
pub const CLEANUP_INTERVAL: StdDuration = StdDuration::from_secs(600);
const CLEANUP_LOCK: i64 = 0x6861_696c_5f73_6967;

pub const SIGN_IN_SUCCEEDED: &str = "sign_in_succeeded";
pub const SIGN_IN_FAILED: &str = "sign_in_failed";
pub const SIGN_IN_LOCKED: &str = "sign_in_locked";
pub const PASSWORD_CHANGED: &str = "password_changed";

pub fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn is_method_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    id.len() <= 64
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn session_expiry(created_at: OffsetDateTime, now: OffsetDateTime) -> OffsetDateTime {
    (now + SESSION_TTL).min(created_at + SESSION_MAX_AGE)
}

#[derive(Debug)]
pub enum StepResult {
    Prompt {
        step: &'static StepSpec,
        failure: Option<StepFailure>,
    },
    Code(Secret),
    Ended,
    Denied,
    Busy,
}

#[derive(Debug, thiserror::Error)]
pub enum SigninError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Hash(HashError),
    #[error(transparent)]
    Code(#[from] CodeError),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error("the system random number generator failed")]
    Random,
    #[error("the sign-in method does not support the challenge flow")]
    Unsupported,
}

impl SigninError {
    pub fn is_unavailable(&self) -> bool {
        matches!(
            self,
            SigninError::Store(StoreError::Unavailable(_))
                | SigninError::Code(CodeError::Store(StoreError::Unavailable(_)))
                | SigninError::Key(KeyError::Store(StoreError::Unavailable(_)))
                | SigninError::Key(KeyError::Timeout)
        )
    }
}

impl From<sqlx::Error> for SigninError {
    fn from(error: sqlx::Error) -> SigninError {
        SigninError::Store(error.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestProblem {
    Challenge,
    Method,
    Binding,
    Input,
}

impl RequestProblem {
    pub fn label(self) -> &'static str {
        match self {
            RequestProblem::Challenge => "code_challenge",
            RequestProblem::Method => "method",
            RequestProblem::Binding => "binding",
            RequestProblem::Input => "input_format",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            RequestProblem::Challenge => {
                "the first request needs a base64url SHA-256 code_challenge with code_challenge_method=S256"
            }
            RequestProblem::Method => "the sign-in method is not available",
            RequestProblem::Binding => {
                "the request does not match the client, method, PKCE challenge or device of the sign-in session"
            }
            RequestProblem::Input => "a parameter contains control characters",
        }
    }
}

#[derive(Debug)]
pub enum ChallengeOutcome {
    Step { step: ChallengeStep, failed: bool },
    Code(Secret),
    InvalidRequest(RequestProblem),
    InvalidSession,
    Denied,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SigninSettings {
    pub policy: PasswordPolicy,
    pub lockout: LockoutPolicy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SigninCleanup {
    pub ran: bool,
    pub sessions: u64,
    pub failures: u64,
    pub known_networks: u64,
}

struct Flight<'a> {
    active: &'a Mutex<HashSet<Uuid>>,
    id: Uuid,
}

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

struct Inner {
    tokens: TokenService,
    plugins: Arc<PluginRegistry>,
    hasher: PasswordHasher,
    secrets: Arc<dyn SecretStore>,
    settings: SigninSettings,
    key: OnceCell<Arc<FailureKey>>,
    in_flight: Mutex<HashSet<Uuid>>,
    audit_budget: AuditBudget,
    lock_budget: AuditBudget,
}

#[derive(Clone)]
pub struct SigninService {
    inner: Arc<Inner>,
}

fn requested_device(request: &ChallengeRequest) -> Option<Uuid> {
    request
        .device_id
        .as_deref()
        .filter(|_| request.client_id.has_device())
        .and_then(|id| Uuid::try_parse(id).ok())
}

fn binding_matches(session: &SigninSession, request: &ChallengeRequest) -> bool {
    session.client_id == request.client_id.as_str()
        && session.method_id == request.method
        && request
            .code_challenge
            .as_deref()
            .is_none_or(|challenge| challenge == session.code_challenge)
        && (request.device_id.is_none() || requested_device(request) == session.device_id)
}

impl SigninService {
    pub fn new(
        tokens: TokenService,
        plugins: Arc<PluginRegistry>,
        hasher: PasswordHasher,
        secrets: Arc<dyn SecretStore>,
        settings: SigninSettings,
    ) -> Result<SigninService, StepSpecError> {
        for plugin in plugins.iter() {
            validate_steps(plugin.steps())?;
        }
        Ok(SigninService {
            inner: Arc::new(Inner {
                tokens,
                plugins,
                hasher,
                secrets,
                settings,
                key: OnceCell::new(),
                in_flight: Mutex::new(HashSet::new()),
                audit_budget: AuditBudget::default(),
                lock_budget: AuditBudget::default(),
            }),
        })
    }

    pub async fn prepare(&self) -> Result<(), SigninError> {
        match self.inner.tokens.scope().await {
            Ok(scope) => self.failure_key(&scope).await.map(drop),
            Err(StoreError::NoOrganisation) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn failure_key(&self, scope: &OrgScope) -> Result<Arc<FailureKey>, SigninError> {
        let key = self
            .inner
            .key
            .get_or_try_init(|| async {
                key::load_or_create(self.pool(), self.inner.secrets.as_ref(), scope)
                    .await
                    .map(Arc::new)
            })
            .await?;
        Ok(key.clone())
    }

    fn audit_allowed(&self, user_id: Uuid) -> bool {
        self.inner.audit_budget.allow(user_id, Instant::now())
    }

    fn lock_audit_allowed(&self, user_id: Uuid) -> bool {
        self.inner.lock_budget.allow(user_id, Instant::now())
    }

    fn claim(&self, id: Uuid) -> Option<Flight<'_>> {
        let mut active = self
            .inner
            .in_flight
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !active.insert(id) {
            return None;
        }
        Some(Flight {
            active: &self.inner.in_flight,
            id,
        })
    }

    pub fn tokens(&self) -> &TokenService {
        &self.inner.tokens
    }

    pub fn hasher(&self) -> &PasswordHasher {
        &self.inner.hasher
    }

    pub fn settings(&self) -> &SigninSettings {
        &self.inner.settings
    }

    pub fn pool(&self) -> &PgPool {
        self.inner.tokens.pool()
    }

    async fn method(
        &self,
        scope: &OrgScope,
        id: &str,
    ) -> Result<Option<(MethodRow, Arc<dyn AuthMethodPlugin>)>, SigninError> {
        let Some(row) = auth_methods::find(self.pool(), scope, id).await? else {
            return Ok(None);
        };
        if !row.enabled {
            return Ok(None);
        }
        let Some(plugin) = self.inner.plugins.get(&row.kind).cloned() else {
            return Ok(None);
        };
        if plugin.flow() != Flow::Challenge || plugin.steps().is_empty() {
            return Ok(None);
        }
        Ok(Some((row, plugin)))
    }

    pub async fn challenge(
        &self,
        request: &ChallengeRequest,
        client_address: Option<IpAddr>,
    ) -> Result<ChallengeOutcome, SigninError> {
        let scope = match self.inner.tokens.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => {
                return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Method));
            }
            Err(error) => return Err(error.into()),
        };
        if !is_method_id(&request.method) {
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Method));
        }
        if request.device_id.as_deref().is_some_and(has_control) {
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Input));
        }
        let now = self.inner.tokens.now();
        match &request.auth_session {
            None => self.begin(&scope, now, request).await,
            Some(token) => {
                self.resume(&scope, now, request, token, client_address)
                    .await
            }
        }
    }

    async fn begin(
        &self,
        scope: &OrgScope,
        now: OffsetDateTime,
        request: &ChallengeRequest,
    ) -> Result<ChallengeOutcome, SigninError> {
        let Some(challenge) = request
            .code_challenge
            .as_deref()
            .filter(|challenge| codes::is_s256_challenge(challenge))
        else {
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Challenge));
        };
        let Some((method, plugin)) = self.method(scope, &request.method).await? else {
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Method));
        };
        let Some(first) = plugin.steps().first() else {
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Method));
        };
        let (token, hash) = session::generate().ok_or(SigninError::Random)?;
        signin_sessions::insert(
            self.pool(),
            scope,
            &NewSigninSession {
                hash,
                method_id: method.id,
                step: first.id.to_owned(),
                client_id: request.client_id.as_str().to_owned(),
                code_challenge: challenge.to_owned(),
                device_id: requested_device(request),
                created_at: now,
                expires_at: now + SESSION_TTL,
            },
        )
        .await?;
        Ok(ChallengeOutcome::Step {
            step: first.render(token, None),
            failed: false,
        })
    }

    async fn resume(
        &self,
        scope: &OrgScope,
        now: OffsetDateTime,
        request: &ChallengeRequest,
        token: &Secret,
        client_address: Option<IpAddr>,
    ) -> Result<ChallengeOutcome, SigninError> {
        if !session::is_well_formed(token.expose()) {
            return Ok(ChallengeOutcome::InvalidSession);
        }
        let hash = session::hash(token.expose());
        let Some(session) = signin_sessions::find_by_hash(self.pool(), scope, &hash).await? else {
            return Ok(ChallengeOutcome::InvalidSession);
        };
        if !session.is_active(now) {
            return Ok(ChallengeOutcome::InvalidSession);
        }
        if !binding_matches(&session, request) {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Binding));
        }
        let Some((_, plugin)) = self.method(scope, &session.method_id).await? else {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Method));
        };
        let steps = plugin.steps();
        let Some(current) = steps.iter().find(|step| step.id == session.step) else {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(ChallengeOutcome::InvalidSession);
        };
        let malformed = current.fields.iter().any(|field| {
            field.kind == InputKind::Secret
                && request
                    .inputs
                    .get(field.name)
                    .is_some_and(|value| has_control(value.expose()))
        });
        if malformed {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(ChallengeOutcome::InvalidRequest(RequestProblem::Input));
        }
        let Some(_flight) = self.claim(session.id) else {
            return Ok(ChallengeOutcome::Step {
                step: current.render(token.clone(), None),
                failed: false,
            });
        };
        let key = self.failure_key(scope).await?;
        let attempt = StepAttempt {
            service: self,
            scope,
            now,
            session: &session,
            steps,
            inputs: &request.inputs,
            client_address,
            network: NetworkGroup::of(client_address),
            key,
        };
        let result = plugin.challenge(attempt).await?;
        Ok(match result {
            StepResult::Prompt { step, failure } => ChallengeOutcome::Step {
                failed: failure.is_some(),
                step: step.render(token.clone(), failure),
            },
            StepResult::Code(code) => ChallengeOutcome::Code(code),
            StepResult::Ended => ChallengeOutcome::InvalidSession,
            StepResult::Denied => ChallengeOutcome::Denied,
            StepResult::Busy => ChallengeOutcome::Busy,
        })
    }

    pub async fn abandon(&self, request: &ChallengeRequest) -> Result<(), SigninError> {
        let Some(token) = request.auth_session.as_ref() else {
            return Ok(());
        };
        if !session::is_well_formed(token.expose()) {
            return Ok(());
        }
        let scope = match self.inner.tokens.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let hash = session::hash(token.expose());
        if let Some(session) = signin_sessions::find_by_hash(self.pool(), &scope, &hash).await? {
            let now = self.inner.tokens.now();
            signin_sessions::finish(self.pool(), &scope, session.id, now).await?;
        }
        Ok(())
    }

    pub async fn clean_up(&self) -> Result<SigninCleanup, SigninError> {
        let scope = match self.inner.tokens.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => return Ok(SigninCleanup::default()),
            Err(error) => return Err(error.into()),
        };
        let now = self.inner.tokens.now();
        let mut tx = self.pool().begin().await?;
        let locked: bool = sqlx::query_scalar("select pg_try_advisory_xact_lock($1)")
            .bind(CLEANUP_LOCK)
            .fetch_one(&mut *tx)
            .await?;
        if !locked {
            tx.rollback().await?;
            return Ok(SigninCleanup::default());
        }
        let sessions = signin_sessions::delete_inactive(&mut *tx, &scope, now).await?;
        let lockout = self.inner.settings.lockout;
        let failures =
            signin_failures::delete_stale(&mut *tx, &scope, lockout.stale_before(now)).await?;
        let known_networks =
            known_networks::delete_stale(&mut *tx, &scope, lockout.known_since(now)).await?;
        tx.commit().await?;
        Ok(SigninCleanup {
            ran: true,
            sessions,
            failures,
            known_networks,
        })
    }
}
