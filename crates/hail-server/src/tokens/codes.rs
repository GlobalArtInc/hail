use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use serde_json::json;
use sqlx::{PgConnection, PgExecutor};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::opaque::{self, RandomError};
use crate::store::audit::{self, NewAuditEvent};
use crate::store::authorization_codes::{self, NewAuthorizationCode};
use crate::store::refresh_families::TokenHash;
use crate::store::{OrgScope, StoreError, sessions};

pub const CODE_TTL: Duration = Duration::seconds(60);
pub const MAX_REDIRECT_URI_LEN: usize = 2048;
const REUSE_ACTION: &str = "authorization_code_reuse";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeParams {
    pub client_id: ClientId,
    pub user_id: Uuid,
    pub code_challenge: String,
    pub device_id: Option<String>,
    pub redirect_uri: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum CodeError {
    #[error("the client id is not a Hail client")]
    UnknownClient,
    #[error("the code challenge is not a base64url SHA-256 value")]
    InvalidChallenge,
    #[error("the redirect uri is empty, too long or contains control characters or spaces")]
    InvalidRedirectUri,
    #[error(transparent)]
    Random(#[from] RandomError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeGrant {
    pub code_id: Uuid,
    pub client_id: ClientId,
    pub user_id: Uuid,
    pub device_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeRejection {
    Unknown,
    Expired,
    Reused,
    ClientMismatch,
    RedirectMismatch,
    VerifierMismatch,
}

impl CodeRejection {
    pub fn label(self) -> &'static str {
        match self {
            CodeRejection::Unknown => "code_unknown",
            CodeRejection::Expired => "code_expired",
            CodeRejection::Reused => "code_reused",
            CodeRejection::ClientMismatch => "code_client_mismatch",
            CodeRejection::RedirectMismatch => "code_redirect_mismatch",
            CodeRejection::VerifierMismatch => "code_verifier_mismatch",
        }
    }

    pub fn keeps_changes(self) -> bool {
        !matches!(self, CodeRejection::Unknown | CodeRejection::Expired)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExchangeError {
    #[error("the authorization code was rejected ({})", .0.label())]
    Rejected(CodeRejection),
    #[error(transparent)]
    Store(#[from] StoreError),
}

pub fn is_s256_challenge(challenge: &str) -> bool {
    opaque::is_well_formed(challenge)
        && URL_SAFE_NO_PAD
            .decode(challenge)
            .is_ok_and(|bytes| bytes.len() == 32)
}

pub fn is_code_verifier(verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
}

pub fn s256_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(opaque::sha256(verifier.as_bytes()))
}

pub fn verifier_matches(verifier: &str, challenge: &str) -> bool {
    if !is_code_verifier(verifier) {
        return false;
    }
    s256_challenge(verifier)
        .as_bytes()
        .ct_eq(challenge.as_bytes())
        .into()
}

fn is_redirect_uri(uri: &str) -> bool {
    !uri.is_empty()
        && uri.len() <= MAX_REDIRECT_URI_LEN
        && !uri.chars().any(|c| c.is_control() || c.is_whitespace())
}

pub async fn issue<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    now: OffsetDateTime,
    params: &CodeParams,
) -> Result<Secret, CodeError> {
    if !params.client_id.is_known() {
        return Err(CodeError::UnknownClient);
    }
    if !is_s256_challenge(&params.code_challenge) {
        return Err(CodeError::InvalidChallenge);
    }
    if params
        .redirect_uri
        .as_deref()
        .is_some_and(|uri| !is_redirect_uri(uri))
    {
        return Err(CodeError::InvalidRedirectUri);
    }
    let device_id = params
        .device_id
        .as_deref()
        .filter(|_| params.client_id.has_device())
        .and_then(|id| Uuid::try_parse(id).ok());
    let (code, hash) = opaque::generate()?;
    authorization_codes::insert(
        db,
        scope,
        &NewAuthorizationCode {
            hash,
            client_id: params.client_id.as_str().to_owned(),
            user_id: params.user_id,
            code_challenge: params.code_challenge.clone(),
            device_id,
            redirect_uri: params.redirect_uri.clone(),
            created_at: now,
            expires_at: now + CODE_TTL,
        },
    )
    .await?;
    Ok(code)
}

pub async fn exchange(
    connection: &mut PgConnection,
    scope: &OrgScope,
    now: OffsetDateTime,
    client_id: &ClientId,
    code: &Secret,
    code_verifier: &Secret,
    redirect_uri: Option<&str>,
) -> Result<CodeGrant, ExchangeError> {
    if !opaque::is_well_formed(code.expose()) {
        return Err(ExchangeError::Rejected(CodeRejection::Unknown));
    }
    let hash = opaque::hash(code.expose());
    let Some(row) = authorization_codes::consume(&mut *connection, scope, &hash, now).await? else {
        let rejection = unusable(connection, scope, &hash).await?;
        return Err(ExchangeError::Rejected(rejection));
    };
    let rejection = if row.client_id != client_id.as_str() {
        Some(CodeRejection::ClientMismatch)
    } else if row.redirect_uri.as_deref() != redirect_uri {
        Some(CodeRejection::RedirectMismatch)
    } else if !verifier_matches(code_verifier.expose(), &row.code_challenge) {
        Some(CodeRejection::VerifierMismatch)
    } else {
        None
    };
    if let Some(rejection) = rejection {
        return Err(ExchangeError::Rejected(rejection));
    }
    Ok(CodeGrant {
        code_id: row.id,
        client_id: ClientId::from(row.client_id),
        user_id: row.user_id,
        device_id: row.device_id,
    })
}

async fn unusable(
    connection: &mut PgConnection,
    scope: &OrgScope,
    hash: &TokenHash,
) -> Result<CodeRejection, StoreError> {
    let Some(code) = authorization_codes::find(&mut *connection, scope, hash).await? else {
        return Ok(CodeRejection::Unknown);
    };
    if code.consumed_at.is_none() {
        return Ok(CodeRejection::Expired);
    }
    if let Some(session_id) = code.session_id {
        sessions::revoke(&mut *connection, scope, session_id).await?;
    }
    let target = match code.session_id {
        Some(session_id) => format!("session:{session_id}"),
        None => format!("authorization_code:{}", code.id),
    };
    audit::append(
        &mut *connection,
        scope,
        &NewAuditEvent {
            actor: format!("user:{}", code.user_id),
            action: REUSE_ACTION.to_owned(),
            target: Some(target),
            details: json!({
                "code_id": code.id.to_string(),
                "client_id": code.client_id,
                "session_id": code.session_id.map(|id| id.to_string()),
                "session_revoked": code.session_id.is_some(),
            }),
        },
    )
    .await?;
    tracing::warn!(
        code_id = %code.id,
        user_id = %code.user_id,
        session_id = ?code.session_id,
        "authorization code presented again; the tokens issued for it are revoked"
    );
    Ok(CodeRejection::Reused)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_7636_VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const RFC_7636_CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    #[test]
    fn s256_matches_the_rfc_7636_example() {
        assert_eq!(s256_challenge(RFC_7636_VERIFIER), RFC_7636_CHALLENGE);
        assert!(verifier_matches(RFC_7636_VERIFIER, RFC_7636_CHALLENGE));
        assert!(is_s256_challenge(RFC_7636_CHALLENGE));
    }

    #[test]
    fn wrong_or_malformed_verifiers_do_not_match() {
        let other = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXl";
        assert!(!verifier_matches(other, RFC_7636_CHALLENGE));
        assert!(!verifier_matches(
            &RFC_7636_VERIFIER[..42],
            RFC_7636_CHALLENGE
        ));
        assert!(!verifier_matches(&"a".repeat(129), RFC_7636_CHALLENGE));
        assert!(!verifier_matches(
            &format!("{} ", &RFC_7636_VERIFIER[..42]),
            RFC_7636_CHALLENGE
        ));
        assert!(!verifier_matches(RFC_7636_CHALLENGE, RFC_7636_CHALLENGE));
    }

    #[test]
    fn only_canonical_sha256_challenges_are_accepted() {
        assert!(!is_s256_challenge(RFC_7636_VERIFIER.trim_end_matches('k')));
        assert!(!is_s256_challenge(&format!("{RFC_7636_CHALLENGE}A")));
        assert!(!is_s256_challenge(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cN"
        ));
    }
}
