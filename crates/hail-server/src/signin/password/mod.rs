mod change;
mod credentials;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;
use uuid::Uuid;

use super::{
    FieldSpec, InputKind, LockedSession, SIGN_IN_FAILED, SIGN_IN_LOCKED, SigninError, StepAttempt,
    StepFailure, StepResult, StepSpec,
};
use crate::i18n::Key;
use crate::passwords::{HashError, HashTicket};
use crate::store::refresh_families::TokenHash;
use crate::store::signin_failures::Trigger;

pub const CREDENTIALS: StepSpec = StepSpec {
    id: "credentials",
    fields: &[
        FieldSpec {
            name: "username",
            kind: InputKind::Text,
            label: Key::FieldUsername,
        },
        FieldSpec {
            name: "password",
            kind: InputKind::Secret,
            label: Key::FieldPassword,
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
            label: Key::FieldNewPassword,
        },
        FieldSpec {
            name: "confirm_password",
            kind: InputKind::Secret,
            label: Key::FieldConfirmPassword,
        },
    ],
    message: Some(Key::StepChangePassword),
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
        step if step == CREDENTIALS.id => credentials::credentials(&attempt).await,
        step if step == CHANGE_PASSWORD.id => change::change_password(&attempt).await,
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
