use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use serde_json::json;
use subtle::ConstantTimeEq;
use time::OffsetDateTime;
use uuid::Uuid;

use super::lockout::failure_key;
use super::{
    FieldSpec, InputKind, PASSWORD_CHANGED, SIGN_IN_FAILED, SIGN_IN_LOCKED, SigninError,
    StepAttempt, StepFailure, StepResult, StepSpec,
};
use crate::passwords::{
    HashError, HashTicket, PolicyViolation, Replacement, normalize_username, plaintext,
};
use crate::store::refresh_families::TokenHash;
use crate::store::signin_failures::{self, Reservation};
use crate::store::user_passwords::{self, PasswordRecord};
use crate::store::users::{self, User, UserStatus};
use crate::store::{authorization_codes, sessions};

pub const CREDENTIALS: StepSpec = StepSpec {
    id: "credentials",
    fields: &[
        FieldSpec {
            name: "username",
            kind: InputKind::Text,
            label: "Email",
        },
        FieldSpec {
            name: "password",
            kind: InputKind::Secret,
            label: "Password",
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
            label: "New password",
        },
        FieldSpec {
            name: "confirm_password",
            kind: InputKind::Secret,
            label: "Repeat the new password",
        },
    ],
    message: Some("Choose a new password to continue."),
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
        }
    }
}

struct Rejection<'k> {
    reason: Reason,
    user_id: Option<Uuid>,
    key: Option<&'k TokenHash>,
    lock: Option<(OffsetDateTime, i32)>,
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

async fn find_account(
    attempt: &StepAttempt<'_>,
    username: &str,
) -> Result<Option<(User, Option<PasswordRecord>)>, SigninError> {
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
        return reject(
            attempt,
            Rejection {
                reason: Reason::MissingInput,
                user_id: None,
                key: None,
                lock: None,
            },
        )
        .await;
    };
    let key = failure_key(attempt.scope(), &username);
    let hashing = if settings.policy.fits(password.expose()) {
        match ticket(attempt)? {
            Some(ticket) => Some(ticket),
            None => return Ok(StepResult::Busy),
        }
    } else {
        None
    };
    let now = attempt.now();
    let lockout = settings.lockout;
    let reservation = signin_failures::reserve(
        service.pool(),
        attempt.scope(),
        &key,
        now,
        lockout.window(now),
        |failures| now + lockout.lock_for(failures),
    )
    .await?;
    let account = find_account(attempt, &username).await?;
    let user_id = account.as_ref().map(|(user, _)| user.id);
    let (lock, admitted) = match reservation {
        Reservation::Locked => (None, false),
        Reservation::Admitted {
            count,
            locked_until,
        } => (locked_until.map(|until| (until, count)), true),
    };
    if !admitted {
        return reject(
            attempt,
            Rejection {
                reason: Reason::Locked,
                user_id,
                key: Some(&key),
                lock: None,
            },
        )
        .await;
    }
    let reason = match &account {
        None => Reason::UnknownUser,
        Some((_, None)) => Reason::NoPassword,
        Some((_, Some(_))) => Reason::WrongPassword,
    };
    let rejection = Rejection {
        reason,
        user_id,
        key: Some(&key),
        lock,
    };
    let Some(hashing) = hashing else {
        return reject(attempt, rejection).await;
    };
    let stored = account
        .as_ref()
        .and_then(|(_, record)| record.as_ref())
        .map(|record| record.hash.clone());
    let verdict = match hashing.verify(stored, plaintext(password)).await {
        Ok(verdict) => verdict,
        Err(HashError::Malformed) => {
            tracing::error!(
                user_id = ?user_id,
                "the stored password hash cannot be used; reset the password"
            );
            return reject(attempt, rejection).await;
        }
        Err(HashError::TooLong) => return reject(attempt, rejection).await,
        Err(error) => return Err(SigninError::Hash(error)),
    };
    match account {
        Some((user, Some(record))) if verdict.matches => {
            accept(attempt, &key, user, record, verdict.rehash).await
        }
        _ => reject(attempt, rejection).await,
    }
}

async fn reject(
    attempt: &StepAttempt<'_>,
    rejection: Rejection<'_>,
) -> Result<StepResult, SigninError> {
    let mut session = match attempt.lock().await? {
        Ok(session) => session,
        Err(settled) => return Ok(settled),
    };
    let username_key = rejection.key.map(|key| URL_SAFE_NO_PAD.encode(key));
    session
        .audit(
            SIGN_IN_FAILED,
            rejection.user_id,
            json!({ "reason": rejection.reason.label(), "username_key": username_key }),
        )
        .await?;
    if let Some((until, failures)) = rejection.lock {
        let until = until
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        session
            .audit(
                SIGN_IN_LOCKED,
                rejection.user_id,
                json!({ "locked_until": until, "failures": failures, "username_key": username_key }),
            )
            .await?;
        tracing::warn!(
            user_id = ?rejection.user_id,
            failures,
            "sign-in attempts for an account name are paused after repeated failures"
        );
    }
    session
        .fail(&CREDENTIALS, StepFailure::invalid_credentials())
        .await
}

async fn accept(
    attempt: &StepAttempt<'_>,
    key: &TokenHash,
    user: User,
    record: PasswordRecord,
    rehash: Option<String>,
) -> Result<StepResult, SigninError> {
    let scope = attempt.scope();
    let mut session = match attempt.lock().await? {
        Ok(session) => session,
        Err(settled) => return Ok(settled),
    };
    signin_failures::clear(session.connection(), scope, key).await?;
    if let Some(hash) = rehash {
        user_passwords::rehash(session.connection(), scope, user.id, &record.hash, &hash).await?;
    }
    if user.status != UserStatus::Active {
        session
            .audit(
                SIGN_IN_FAILED,
                Some(user.id),
                json!({ "reason": Reason::Disabled.label() }),
            )
            .await?;
        return session.deny().await;
    }
    if record.must_change || user.must_change_password {
        return session
            .advance(&CHANGE_PASSWORD, user.id, Some(record.changed_at))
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

fn same_secret(left: &Secret, right: &Secret) -> bool {
    left.expose()
        .as_bytes()
        .ct_eq(right.expose().as_bytes())
        .into()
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
        locked_session
            .audit(
                SIGN_IN_FAILED,
                Some(user.id),
                json!({ "reason": Reason::Disabled.label() }),
            )
            .await?;
        return locked_session.deny().await;
    }
    let Some(new_password) = attempt.input("new_password") else {
        return refuse(
            attempt,
            StepFailure::password_policy(PolicyViolation::Blank, &policy),
        )
        .await;
    };
    let confirmed = attempt
        .input("confirm_password")
        .is_some_and(|confirm| same_secret(confirm, new_password));
    if !confirmed {
        return refuse(attempt, StepFailure::password_mismatch()).await;
    }
    if let Err(violation) = policy.check(new_password.expose(), &user.email) {
        return refuse(attempt, StepFailure::password_policy(violation, &policy)).await;
    }
    let Some(hashing) = ticket(attempt)? else {
        return Ok(StepResult::Busy);
    };
    let replacement = match hashing
        .replace(record.hash.clone(), plaintext(new_password))
        .await
    {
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
    authorization_codes::delete_unused_for_user(locked_session.connection(), scope, user.id)
        .await?;
    let changed = user_passwords::change(
        locked_session.connection(),
        scope,
        user.id,
        verified_at,
        &hash,
    )
    .await?;
    if changed.is_none() {
        return locked_session.end().await;
    }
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
