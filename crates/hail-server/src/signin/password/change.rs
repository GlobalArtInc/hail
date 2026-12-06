use serde_json::json;
use subtle::ConstantTimeEq;

use super::{CHANGE_PASSWORD, Reason, ticket};
use crate::passwords::{HashError, PolicyViolation, Replacement, method, normalize_password};
use crate::signin::{
    PASSWORD_CHANGED, SIGN_IN_FAILED, SigninError, StepAttempt, StepFailure, StepResult,
};
use crate::store::users::UserStatus;
use crate::store::{auth_methods, authorization_codes, sessions, user_passwords, users};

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

pub(super) async fn change_password(attempt: &StepAttempt<'_>) -> Result<StepResult, SigninError> {
    let service = attempt.service();
    let scope = attempt.scope();
    let session = attempt.session();
    let policy = match auth_methods::find(service.pool(), scope, &session.method_id).await? {
        Some(method) => method::policy_for(service.settings().policy, &method.config),
        None => service.settings().policy,
    };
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
