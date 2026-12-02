use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use super::{
    FieldSpec, InputKind, LockedSession, LockoutPolicy, MAX_USERNAME_BYTES, PASSWORD_CHANGED,
    SIGN_IN_FAILED, SIGN_IN_LOCKED, SigninError, StepAttempt, StepFailure, StepResult, StepSpec,
    has_control, text,
};
use crate::passwords::{
    HashError, HashTicket, PolicyViolation, Replacement, normalize_password, normalize_username,
    plaintext,
};
use crate::store::refresh_families::TokenHash;
use crate::store::signin_failures::{self, Counter, Reservation, Trigger};
use crate::store::user_passwords::{self, PasswordRecord};
use crate::store::users::{self, User, UserStatus};
use crate::store::{OrgScope, StoreError, authorization_codes, known_networks, sessions};

pub const CREDENTIALS: StepSpec = StepSpec {
    id: "credentials",
    fields: &[
        FieldSpec {
            name: "username",
            kind: InputKind::Text,
            label: text::USERNAME_LABEL,
        },
        FieldSpec {
            name: "password",
            kind: InputKind::Secret,
            label: text::PASSWORD_LABEL,
        },
    ],
    message: None,
};

pub const CHANGE_PASSWORD: StepSpec = StepSpec {
    id: "change_password",
    fields: &[
        FieldSpec {
            name: "new_password",
            kind: InputKind::Secret,
            label: text::NEW_PASSWORD_LABEL,
        },
        FieldSpec {
            name: "confirm_password",
            kind: InputKind::Secret,
            label: text::CONFIRM_PASSWORD_LABEL,
        },
    ],
    message: Some(text::CHANGE_PASSWORD_MESSAGE),
};

pub static PASSWORD_STEPS: [StepSpec; 2] = [CREDENTIALS, CHANGE_PASSWORD];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    MissingInput,
    UnknownUser,
    NoPassword,
    WrongPassword,
    Locked,
    Disabled,
    ChangedDuringCheck,
}

impl Reason {
    fn label(self) -> &'static str {
        match self {
            Reason::MissingInput => "missing_input",
            Reason::UnknownUser => "unknown_user",
            Reason::NoPassword => "no_password",
            Reason::WrongPassword => "wrong_password",
            Reason::Locked => "locked",
            Reason::Disabled => "disabled",
            Reason::ChangedDuringCheck => "changed_during_check",
        }
    }
}

struct Rejection {
    reason: Reason,
    user_id: Option<Uuid>,
    name_key: Option<TokenHash>,
    triggered: Vec<Trigger>,
}

impl Rejection {
    fn plain(reason: Reason, user_id: Option<Uuid>) -> Rejection {
        Rejection {
            reason,
            user_id,
            name_key: None,
            triggered: Vec::new(),
        }
    }
}

pub async fn challenge(attempt: StepAttempt<'_>) -> Result<StepResult, SigninError> {
    match attempt.session().step.as_str() {
        step if step == CREDENTIALS.id => credentials(&attempt).await,
        step if step == CHANGE_PASSWORD.id => change_password(&attempt).await,
        _ => Ok(StepResult::Ended),
    }
}

fn ticket(attempt: &StepAttempt<'_>) -> Result<Option<HashTicket>, SigninError> {
    match attempt.service().hasher().ticket() {
        Ok(ticket) => Ok(Some(ticket)),
        Err(HashError::Busy) => Ok(None),
        Err(error) => Err(SigninError::Hash(error)),
    }
}

fn searchable(username: &str) -> bool {
    !has_control(username) && username.len() <= MAX_USERNAME_BYTES
}

async fn find_account(
    attempt: &StepAttempt<'_>,
    username: &str,
) -> Result<Option<(User, Option<PasswordRecord>)>, SigninError> {
    if !searchable(username) {
        return Ok(None);
    }
    let found =
        users::find_for_sign_in(attempt.service().pool(), attempt.scope(), username).await?;
    Ok(found.filter(|(user, _)| normalize_username(&user.email) == username))
}

async fn credentials(attempt: &StepAttempt<'_>) -> Result<StepResult, SigninError> {
    let service = attempt.service();
    let settings = service.settings();
    let username = attempt
        .input("username")
        .map(|value| normalize_username(value.expose()))
        .filter(|name| !name.is_empty());
    let (Some(username), Some(password)) = (username, attempt.input("password")) else {
        return reject(attempt, Rejection::plain(Reason::MissingInput, None)).await;
    };
    let password = plaintext(password);
    let scope = attempt.scope();
    let now = attempt.now();
    let lockout = settings.lockout;
    let failure_key = attempt.failure_key();
    let local_key = failure_key.network(scope, &username, attempt.network());
    let name_key = failure_key.name(scope, &username);
    let known_key = failure_key.known_network(scope, &username, attempt.network());
    let known = match &known_key {
        Some(key) => {
            known_networks::is_known(service.pool(), scope, key, lockout.known_since(now)).await?
        }
        None => false,
    };
    let hashing = if password.len() <= settings.policy.max_bytes {
        match ticket(attempt)? {
            Some(ticket) => Some(ticket),
            None => return Ok(StepResult::Busy),
        }
    } else {
        None
    };
    let local_lock = move |failures: i32| now + lockout.lock_for(failures);
    let name_lock = move |_: i32| now + lockout.max;
    let counters = [
        Counter {
            key: &local_key,
            threshold: lockout.local_threshold(),
            lock_until: &local_lock,
        },
        Counter {
            key: &name_key,
            threshold: lockout.name_threshold(),
            lock_until: &name_lock,
        },
    ];
    let reserved = if known { &counters[..1] } else { &counters[..] };
    let reservation = signin_failures::reserve(
        service.pool(),
        scope,
        now,
        lockout.stale_before(now),
        reserved,
    )
    .await?;
    let triggered = match reservation {
        Reservation::Locked => {
            return reject(attempt, Rejection::plain(Reason::Locked, None)).await;
        }
        Reservation::Admitted { triggered } => triggered,
    };
    let hold = Hold::new(
        attempt,
        Reserved {
            local: local_key,
            name: (!known).then_some(name_key),
            known: known_key,
        },
    );
    let account = find_account(attempt, &username).await?;
    let user_id = account.as_ref().map(|(user, _)| user.id);
    let reason = match &account {
        None => Reason::UnknownUser,
        Some((_, None)) => Reason::NoPassword,
        Some((_, Some(_))) => Reason::WrongPassword,
    };
    let rejection = Rejection {
        reason,
        user_id,
        name_key: Some(name_key),
        triggered,
    };
    let Some(hashing) = hashing else {
        hold.spend();
        return reject(attempt, rejection).await;
    };
    let stored = account
        .as_ref()
        .and_then(|(_, record)| record.as_ref())
        .map(|record| record.hash.clone());
    let verdict = match hashing.verify(stored, password).await {
        Ok(verdict) => verdict,
        Err(HashError::Malformed) => {
            tracing::error!(
                user_id = ?user_id,
                "the stored password hash cannot be used; reset the password"
            );
            hold.spend();
            return reject(attempt, rejection).await;
        }
        Err(HashError::TooLong) => {
            hold.spend();
            return reject(attempt, rejection).await;
        }
        Err(error) => return Err(SigninError::Hash(error)),
    };
    match account {
        Some((user, Some(record))) if verdict.matches => {
            accept(attempt, hold, rejection, user, record, verdict.rehash).await
        }
        _ => {
            hold.spend();
            reject(attempt, rejection).await
        }
    }
}

async fn record_rejection(
    attempt: &StepAttempt<'_>,
    session: &mut LockedSession,
    rejection: &Rejection,
) -> Result<(), SigninError> {
    let Some(user_id) = rejection.user_id else {
        return Ok(());
    };
    let username_key = rejection
        .name_key
        .as_ref()
        .map(|key| URL_SAFE_NO_PAD.encode(key));
    if attempt.audit_allowed(user_id) {
        session
            .audit(
                SIGN_IN_FAILED,
                Some(user_id),
                json!({ "reason": rejection.reason.label(), "username_key": username_key }),
            )
            .await?;
    }
    if let Some(longest) = rejection
        .triggered
        .iter()
        .max_by_key(|trigger| trigger.locked_until)
        && attempt.lock_audit_allowed(user_id)
    {
        let until = longest
            .locked_until
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        let scopes: Vec<&str> = rejection
            .triggered
            .iter()
            .map(|trigger| {
                if trigger.counter == 0 {
                    "network"
                } else {
                    "name"
                }
            })
            .collect();
        session
            .audit(
                SIGN_IN_LOCKED,
                Some(user_id),
                json!({
                    "locked_until": until,
                    "failures": longest.failures,
                    "scopes": scopes,
                    "username_key": username_key,
                }),
            )
            .await?;
        tracing::warn!(
            %user_id,
            failures = longest.failures,
            "sign-in attempts for an account are paused after repeated failures"
        );
    }
    Ok(())
}

async fn reject(
    attempt: &StepAttempt<'_>,
    rejection: Rejection,
) -> Result<StepResult, SigninError> {
    let mut session = match attempt.lock().await? {
        Ok(session) => session,
        Err(settled) => return Ok(settled),
    };
    record_rejection(attempt, &mut session, &rejection).await?;
    session
        .fail(&CREDENTIALS, StepFailure::invalid_credentials())
        .await
}

#[derive(Clone, Copy)]
struct Reserved {
    local: TokenHash,
    name: Option<TokenHash>,
    known: Option<TokenHash>,
}

struct Hold {
    pool: PgPool,
    scope: OrgScope,
    keys: Reserved,
    lockout: LockoutPolicy,
    armed: bool,
}

impl Hold {
    fn new(attempt: &StepAttempt<'_>, keys: Reserved) -> Hold {
        Hold {
            pool: attempt.service().pool().clone(),
            scope: attempt.scope().clone(),
            keys,
            lockout: attempt.service().settings().lockout,
            armed: true,
        }
    }

    fn spend(mut self) {
        self.armed = false;
    }

    fn verified(mut self) -> Reserved {
        self.armed = false;
        self.keys
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("a sign-in failure reservation stays counted: no runtime to return it");
            return;
        };
        runtime.spawn(give_back(
            self.pool.clone(),
            self.scope.clone(),
            self.keys,
            self.lockout,
        ));
    }
}

async fn give_back(pool: PgPool, scope: OrgScope, keys: Reserved, lockout: LockoutPolicy) {
    if let Err(error) = release_reserved(&pool, &scope, &keys, &lockout).await {
        tracing::warn!(%error, "cannot return a sign-in failure reservation");
    }
}

async fn release_reserved(
    pool: &PgPool,
    scope: &OrgScope,
    keys: &Reserved,
    lockout: &LockoutPolicy,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    signin_failures::release(&mut *tx, scope, &keys.local, lockout.local_threshold()).await?;
    if let Some(name) = &keys.name {
        signin_failures::release(&mut *tx, scope, name, lockout.name_threshold()).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn forget(
    connection: &mut PgConnection,
    scope: &OrgScope,
    keys: &Reserved,
    lockout: &LockoutPolicy,
) -> Result<(), StoreError> {
    signin_failures::clear(&mut *connection, scope, &keys.local).await?;
    if let Some(name) = &keys.name {
        signin_failures::release(&mut *connection, scope, name, lockout.name_threshold()).await?;
    }
    Ok(())
}

async fn accept(
    attempt: &StepAttempt<'_>,
    hold: Hold,
    rejection: Rejection,
    user: User,
    record: PasswordRecord,
    rehash: Option<String>,
) -> Result<StepResult, SigninError> {
    let scope = attempt.scope();
    let lockout = attempt.service().settings().lockout;
    let mut session = match attempt.lock().await? {
        Ok(session) => session,
        Err(settled) => {
            let keys = hold.verified();
            let mut tx = attempt.service().pool().begin().await?;
            forget(&mut tx, scope, &keys, &lockout).await?;
            tx.commit().await?;
            return Ok(settled);
        }
    };
    let keys = hold.verified();
    let current = if rehash.is_some() {
        user_passwords::find_for_update(session.connection(), scope, user.id).await?
    } else {
        user_passwords::find_for_share(session.connection(), scope, user.id).await?
    };
    let state = users::status_for_share(session.connection(), scope, user.id).await?;
    let unchanged = current
        .as_ref()
        .is_some_and(|current| current.changed_at == record.changed_at)
        && state.is_some_and(|(status, _)| status == user.status);
    let (Some(current), Some((status, user_must_change)), true) = (current, state, unchanged)
    else {
        let changed = Rejection {
            reason: Reason::ChangedDuringCheck,
            ..rejection
        };
        record_rejection(attempt, &mut session, &changed).await?;
        return session
            .fail(&CREDENTIALS, StepFailure::invalid_credentials())
            .await;
    };
    forget(session.connection(), scope, &keys, &lockout).await?;
    if let Some(known) = &keys.known {
        known_networks::record(session.connection(), scope, known, user.id, attempt.now()).await?;
        known_networks::keep_latest(
            session.connection(),
            scope,
            user.id,
            lockout.kept_networks(),
        )
        .await?;
    }
    if let Some(hash) = rehash {
        user_passwords::rehash(session.connection(), scope, user.id, &current.hash, &hash).await?;
    }
    if status != UserStatus::Active {
        if attempt.audit_allowed(user.id) {
            session
                .audit(
                    SIGN_IN_FAILED,
                    Some(user.id),
                    json!({ "reason": Reason::Disabled.label() }),
                )
                .await?;
        }
        return session.deny().await;
    }
    if current.must_change || user_must_change {
        return session
            .advance(&CHANGE_PASSWORD, user.id, Some(current.changed_at))
            .await;
    }
    session.complete(user.id).await
}

async fn end(attempt: &StepAttempt<'_>) -> Result<StepResult, SigninError> {
    match attempt.lock().await? {
        Ok(session) => session.end().await,
        Err(settled) => Ok(settled),
    }
}

async fn refuse(
    attempt: &StepAttempt<'_>,
    failure: StepFailure,
) -> Result<StepResult, SigninError> {
    match attempt.lock().await? {
        Ok(session) => session.fail(&CHANGE_PASSWORD, failure).await,
        Err(settled) => Ok(settled),
    }
}

async fn change_password(attempt: &StepAttempt<'_>) -> Result<StepResult, SigninError> {
    let service = attempt.service();
    let scope = attempt.scope();
    let policy = service.settings().policy;
    let session = attempt.session();
    let (Some(user_id), Some(verified_at)) = (session.user_id, session.credential_changed_at)
    else {
        return end(attempt).await;
    };
    let user = users::find_by_id(service.pool(), scope, user_id).await?;
    let record = user_passwords::find(service.pool(), scope, user_id).await?;
    let (Some(user), Some(record)) = (user, record) else {
        return end(attempt).await;
    };
    if record.changed_at != verified_at {
        return end(attempt).await;
    }
    if user.status != UserStatus::Active {
        let mut locked_session = match attempt.lock().await? {
            Ok(session) => session,
            Err(settled) => return Ok(settled),
        };
        if attempt.audit_allowed(user.id) {
            locked_session
                .audit(
                    SIGN_IN_FAILED,
                    Some(user.id),
                    json!({ "reason": Reason::Disabled.label() }),
                )
                .await?;
        }
        return locked_session.deny().await;
    }
    let Some(new_password) = attempt.input("new_password") else {
        return refuse(
            attempt,
            StepFailure::password_policy(PolicyViolation::Blank, &policy),
        )
        .await;
    };
    let new_password = normalize_password(new_password.expose());
    let confirmed = attempt.input("confirm_password").is_some_and(|confirm| {
        normalize_password(confirm.expose())
            .as_bytes()
            .ct_eq(new_password.as_bytes())
            .into()
    });
    if !confirmed {
        return refuse(attempt, StepFailure::password_mismatch()).await;
    }
    if let Err(violation) = policy.check(&new_password, &user.email) {
        return refuse(attempt, StepFailure::password_policy(violation, &policy)).await;
    }
    let Some(hashing) = ticket(attempt)? else {
        return Ok(StepResult::Busy);
    };
    let bytes = zeroize::Zeroizing::new(new_password.as_bytes().to_vec());
    let replacement = match hashing.replace(record.hash.clone(), bytes).await {
        Ok(replacement) => replacement,
        Err(HashError::TooLong) => {
            let failure = StepFailure::password_policy(PolicyViolation::TooLong, &policy);
            return refuse(attempt, failure).await;
        }
        Err(error) => return Err(SigninError::Hash(error)),
    };
    let hash = match replacement {
        Replacement::Reused => {
            return refuse(
                attempt,
                StepFailure::password_policy(PolicyViolation::Reused, &policy),
            )
            .await;
        }
        Replacement::Hashed(hash) => hash,
    };
    let mut locked_session = match attempt.lock().await? {
        Ok(session) => session,
        Err(settled) => return Ok(settled),
    };
    let changed = user_passwords::change(
        locked_session.connection(),
        scope,
        user.id,
        verified_at,
        &hash,
    )
    .await?;
    if changed.is_none() {
        return locked_session.discard().await;
    }
    authorization_codes::delete_unused_for_user(locked_session.connection(), scope, user.id)
        .await?;
    users::set_must_change_password(locked_session.connection(), scope, user.id, false).await?;
    let revoked = sessions::revoke_for_user(locked_session.connection(), scope, user.id).await?;
    locked_session
        .audit(
            PASSWORD_CHANGED,
            Some(user.id),
            json!({ "revoked_sessions": revoked, "forced": true }),
        )
        .await?;
    locked_session.complete(user.id).await
}
