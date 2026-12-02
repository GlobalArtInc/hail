mod key;
mod lockout;
mod password;
mod session;
pub mod text;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration as StdDuration, Instant};

use hail_proto::Secret;
use hail_proto::auth::{
    ChallengeField, ChallengeRequest, ChallengeStep, ClientId, FieldKind, StepError,
    validate_field_name,
};
use hail_proto::discovery::Flow;
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::discovery::{AuthMethodPlugin, PluginRegistry};
use crate::passwords::{HashError, PasswordHasher, PasswordPolicy, PolicyViolation};
use crate::secrets::SecretStore;
use crate::store::audit::{self, NewAuditEvent};
use crate::store::auth_methods::{self, MethodRow};
use crate::store::signin_sessions::{self, NewSigninSession, SigninSession, StepChange};
use crate::store::{OrgScope, StoreError, known_networks, signin_failures};
use crate::tokens::TokenService;
use crate::tokens::codes::{self, CodeError, CodeParams};

pub use key::{FailureKey, KEY_BYTES, KeyError, load_or_create as load_or_create_key};
pub use lockout::{
    DEFAULT_BASE, DEFAULT_KNOWN_NETWORK_TTL, DEFAULT_KNOWN_NETWORKS_PER_USER, DEFAULT_MAX,
    DEFAULT_NAME_THRESHOLD, DEFAULT_THRESHOLD, DEFAULT_WINDOW, LockoutPolicy, NetworkGroup,
};
pub use password::{CHANGE_PASSWORD, CREDENTIALS, PASSWORD_STEPS, challenge as password_challenge};
pub use session::{SESSION_BYTES, SESSION_LEN};

pub const SESSION_TTL: time::Duration = time::Duration::minutes(10);
pub const SESSION_MAX_AGE: time::Duration = time::Duration::minutes(30);
pub const MAX_FAILED_INPUTS: i32 = 5;
pub const MAX_USERNAME_BYTES: usize = 320;
pub const AUDITED_FAILURES_PER_MINUTE: u32 = 20;
const AUDIT_WINDOW: StdDuration = StdDuration::from_secs(60);
const AUDIT_CAPACITY: usize = 10_000;
pub const CLEANUP_INTERVAL: StdDuration = StdDuration::from_secs(600);
const CLEANUP_LOCK: i64 = 0x6861_696c_5f73_6967;

pub const SIGN_IN_SUCCEEDED: &str = "sign_in_succeeded";
pub const SIGN_IN_FAILED: &str = "sign_in_failed";
pub const SIGN_IN_LOCKED: &str = "sign_in_locked";
pub const PASSWORD_CHANGED: &str = "password_changed";

const INVALID_CREDENTIALS: &str = "invalid_credentials";
const PASSWORD_MISMATCH: &str = "password_mismatch";
const PASSWORD_POLICY: &str = "password_policy";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Text,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub kind: InputKind,
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepSpec {
    pub id: &'static str,
    pub fields: &'static [FieldSpec],
    pub message: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepSpecError {
    #[error("step id `{0}` must match ^[a-z][a-z0-9_]{{0,63}}$")]
    InvalidStep(String),
    #[error("step `{step}` has an invalid field: {reason}")]
    InvalidField { step: String, reason: String },
    #[error("step `{0}` is described twice or lists a field twice")]
    Duplicate(String),
}

fn is_step_id(id: &str) -> bool {
    let mut chars = id.chars();
    id.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl StepSpec {
    pub fn validate(&self) -> Result<(), StepSpecError> {
        if !is_step_id(self.id) {
            return Err(StepSpecError::InvalidStep(self.id.to_owned()));
        }
        let mut names = BTreeSet::new();
        for field in self.fields {
            validate_field_name(field.name).map_err(|error| StepSpecError::InvalidField {
                step: self.id.to_owned(),
                reason: error.to_string(),
            })?;
            if !names.insert(field.name) {
                return Err(StepSpecError::Duplicate(self.id.to_owned()));
            }
        }
        Ok(())
    }

    pub fn render(&self, auth_session: Secret, failure: Option<StepFailure>) -> ChallengeStep {
        ChallengeStep {
            auth_session,
            step: self.id.to_owned(),
            fields: self
                .fields
                .iter()
                .map(|field| ChallengeField {
                    name: field.name.to_owned(),
                    kind: match field.kind {
                        InputKind::Text => FieldKind::Text,
                        InputKind::Secret => FieldKind::Secret,
                    },
                    label: field.label.to_owned(),
                    required: true,
                    options: None,
                })
                .collect(),
            message: self.message.map(str::to_owned),
            error: failure.map(|failure| StepError {
                code: failure.code.to_owned(),
                message: failure.message,
            }),
        }
    }
}

pub fn validate_steps(steps: &[StepSpec]) -> Result<(), StepSpecError> {
    let mut ids = BTreeSet::new();
    for step in steps {
        step.validate()?;
        if !ids.insert(step.id) {
            return Err(StepSpecError::Duplicate(step.id.to_owned()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepFailure {
    pub code: &'static str,
    pub message: String,
}

impl StepFailure {
    pub fn invalid_credentials() -> StepFailure {
        StepFailure {
            code: INVALID_CREDENTIALS,
            message: text::INVALID_CREDENTIALS.to_owned(),
        }
    }

    pub fn password_mismatch() -> StepFailure {
        StepFailure {
            code: PASSWORD_MISMATCH,
            message: text::PASSWORD_MISMATCH.to_owned(),
        }
    }

    pub fn password_policy(violation: PolicyViolation, policy: &PasswordPolicy) -> StepFailure {
        StepFailure {
            code: PASSWORD_POLICY,
            message: text::policy(violation, policy),
        }
    }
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

#[derive(Default)]
struct AuditBudget {
    entries: Mutex<HashMap<Uuid, (Instant, u32)>>,
}

impl AuditBudget {
    fn allow(&self, user_id: Uuid, now: Instant) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if entries.len() >= AUDIT_CAPACITY && !entries.contains_key(&user_id) {
            entries.retain(|_, (started, _)| now.duration_since(*started) < AUDIT_WINDOW);
            if entries.len() >= AUDIT_CAPACITY {
                return false;
            }
        }
        let entry = entries.entry(user_id).or_insert((now, 0));
        if now.duration_since(entry.0) >= AUDIT_WINDOW {
            *entry = (now, 0);
        }
        if entry.1 >= AUDITED_FAILURES_PER_MINUTE {
            return false;
        }
        entry.1 += 1;
        true
    }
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

pub struct StepAttempt<'a> {
    service: &'a SigninService,
    scope: &'a OrgScope,
    now: OffsetDateTime,
    session: &'a SigninSession,
    steps: &'static [StepSpec],
    inputs: &'a BTreeMap<String, Secret>,
    client_address: Option<IpAddr>,
    network: NetworkGroup,
    key: Arc<FailureKey>,
}

impl std::fmt::Debug for StepAttempt<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StepAttempt")
            .field("session_id", &self.session.id)
            .field("step", &self.session.step)
            .field("inputs", &self.inputs.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

pub struct LockedSession {
    tx: Transaction<'static, Postgres>,
    pool: PgPool,
    scope: OrgScope,
    now: OffsetDateTime,
    session: SigninSession,
    client_address: Option<IpAddr>,
}

impl<'a> StepAttempt<'a> {
    pub fn service(&self) -> &'a SigninService {
        self.service
    }

    pub fn scope(&self) -> &'a OrgScope {
        self.scope
    }

    pub fn now(&self) -> OffsetDateTime {
        self.now
    }

    pub fn session(&self) -> &'a SigninSession {
        self.session
    }

    pub fn input(&self, name: &str) -> Option<&'a Secret> {
        self.inputs.get(name)
    }

    pub fn network(&self) -> &NetworkGroup {
        &self.network
    }

    pub fn failure_key(&self) -> &FailureKey {
        &self.key
    }

    pub fn audit_allowed(&self, user_id: Uuid) -> bool {
        self.service.audit_allowed(user_id)
    }

    pub fn lock_audit_allowed(&self, user_id: Uuid) -> bool {
        self.service.lock_audit_allowed(user_id)
    }

    pub async fn lock(&self) -> Result<Result<LockedSession, StepResult>, SigninError> {
        let mut tx = self.service.pool().begin().await?;
        let current =
            signin_sessions::lock_active(&mut *tx, self.scope, self.session.id, self.now).await?;
        let Some(current) = current else {
            tx.rollback().await?;
            return Ok(Err(StepResult::Ended));
        };
        if current.step != self.session.step {
            tx.rollback().await?;
            return Ok(Err(
                match self.steps.iter().find(|step| step.id == current.step) {
                    Some(step) => StepResult::Prompt {
                        step,
                        failure: None,
                    },
                    None => StepResult::Ended,
                },
            ));
        }
        Ok(Ok(LockedSession {
            tx,
            pool: self.service.pool().clone(),
            scope: self.scope.clone(),
            now: self.now,
            session: current,
            client_address: self.client_address,
        }))
    }
}

impl LockedSession {
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    pub fn session(&self) -> &SigninSession {
        &self.session
    }

    fn details(&self, extra: Value) -> Value {
        let mut details = Map::new();
        details.insert("method_id".to_owned(), json!(self.session.method_id));
        details.insert("client_id".to_owned(), json!(self.session.client_id));
        details.insert(
            "signin_session".to_owned(),
            json!(self.session.id.to_string()),
        );
        if let Some(address) = self.client_address {
            details.insert("client_address".to_owned(), json!(address.to_string()));
        }
        if let Value::Object(extra) = extra {
            details.extend(extra);
        }
        Value::Object(details)
    }

    pub async fn audit(
        &mut self,
        action: &str,
        user_id: Option<Uuid>,
        extra: Value,
    ) -> Result<(), SigninError> {
        let event = NewAuditEvent {
            actor: user_id.map_or_else(|| "anonymous".to_owned(), |id| format!("user:{id}")),
            action: action.to_owned(),
            target: user_id.map(|id| format!("user:{id}")),
            details: self.details(extra),
        };
        audit::append(&mut *self.tx, &self.scope, &event).await?;
        Ok(())
    }

    pub async fn fail(
        mut self,
        step: &'static StepSpec,
        failure: StepFailure,
    ) -> Result<StepResult, SigninError> {
        let updated = signin_sessions::record_failure(
            &mut *self.tx,
            &self.scope,
            self.session.id,
            self.now,
            session_expiry(self.session.created_at, self.now),
            MAX_FAILED_INPUTS,
        )
        .await?;
        self.tx.commit().await?;
        if updated.finished_at.is_some() {
            return Ok(StepResult::Ended);
        }
        Ok(StepResult::Prompt {
            step,
            failure: Some(failure),
        })
    }

    pub async fn advance(
        mut self,
        step: &'static StepSpec,
        user_id: Uuid,
        credential_changed_at: Option<OffsetDateTime>,
    ) -> Result<StepResult, SigninError> {
        signin_sessions::advance(
            &mut *self.tx,
            &self.scope,
            self.session.id,
            &StepChange {
                step: step.id,
                user_id,
                credential_changed_at,
            },
            self.now,
            session_expiry(self.session.created_at, self.now),
        )
        .await?;
        self.tx.commit().await?;
        Ok(StepResult::Prompt {
            step,
            failure: None,
        })
    }

    pub async fn complete(mut self, user_id: Uuid) -> Result<StepResult, SigninError> {
        let params = CodeParams {
            client_id: ClientId::from(self.session.client_id.clone()),
            user_id,
            code_challenge: self.session.code_challenge.clone(),
            device_id: self.session.device_id.map(|id| id.to_string()),
            redirect_uri: None,
        };
        let code = codes::issue(&mut *self.tx, &self.scope, self.now, &params).await?;
        signin_sessions::finish(&mut *self.tx, &self.scope, self.session.id, self.now).await?;
        let extra = json!({ "device_id": self.session.device_id.map(|id| id.to_string()) });
        self.audit(SIGN_IN_SUCCEEDED, Some(user_id), extra).await?;
        self.tx.commit().await?;
        Ok(StepResult::Code(code))
    }

    pub async fn deny(mut self) -> Result<StepResult, SigninError> {
        signin_sessions::finish(&mut *self.tx, &self.scope, self.session.id, self.now).await?;
        self.tx.commit().await?;
        Ok(StepResult::Denied)
    }

    pub async fn discard(self) -> Result<StepResult, SigninError> {
        let LockedSession {
            tx,
            pool,
            scope,
            now,
            session,
            ..
        } = self;
        tx.rollback().await?;
        signin_sessions::finish(&pool, &scope, session.id, now).await?;
        Ok(StepResult::Ended)
    }

    pub async fn end(mut self) -> Result<StepResult, SigninError> {
        signin_sessions::finish(&mut *self.tx, &self.scope, self.session.id, self.now).await?;
        self.tx.commit().await?;
        Ok(StepResult::Ended)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESERVED: StepSpec = StepSpec {
        id: "credentials",
        fields: &[FieldSpec {
            name: "client_id",
            kind: InputKind::Text,
            label: "Client",
        }],
        message: None,
    };

    const REPEATED: StepSpec = StepSpec {
        id: "otp",
        fields: &[
            FieldSpec {
                name: "code",
                kind: InputKind::Text,
                label: "Code",
            },
            FieldSpec {
                name: "code",
                kind: InputKind::Secret,
                label: "Code",
            },
        ],
        message: None,
    };

    #[test]
    fn password_steps_use_valid_unreserved_field_names() {
        validate_steps(&PASSWORD_STEPS).unwrap();
        let rendered = CREDENTIALS.render(Secret::new("session"), None);
        rendered.validate().unwrap();
        assert_eq!(rendered.fields[1].kind, FieldKind::Secret);
        assert!(rendered.fields.iter().all(|field| field.required));
    }

    #[test]
    fn reserved_repeated_or_malformed_names_fail_start_up_validation() {
        assert!(matches!(
            validate_steps(&[RESERVED]),
            Err(StepSpecError::InvalidField { .. })
        ));
        assert!(matches!(
            validate_steps(&[REPEATED]),
            Err(StepSpecError::Duplicate(_))
        ));
        assert!(matches!(
            validate_steps(&[CREDENTIALS, CREDENTIALS]),
            Err(StepSpecError::Duplicate(_))
        ));
        let bad_id = StepSpec {
            id: "Change-Password",
            ..CHANGE_PASSWORD
        };
        assert!(matches!(
            validate_steps(&[bad_id]),
            Err(StepSpecError::InvalidStep(_))
        ));
    }
}
