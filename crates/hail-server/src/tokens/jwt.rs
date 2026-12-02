use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::keys::{Signer, is_kid};

pub const ALGORITHM: &str = "EdDSA";
pub const TOKEN_TYPE: &str = "at+jwt";
pub const AUDIENCE: &str = "hail-api";
pub const CLOCK_LEEWAY_SECS: i64 = 30;
pub const MAX_TOKEN_LEN: usize = 4096;
const SIGNATURE_LEN: usize = 64;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    alg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    typ: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessClaims {
    pub iss: String,
    pub sub: String,
    pub aud: String,
    pub exp: i64,
    pub iat: i64,
    pub jti: String,
    pub sid: String,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub did: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    Malformed,
    Algorithm,
    Type,
    UnknownKey,
    Signature,
    Claims,
    Expired,
}

impl Rejection {
    pub fn label(self) -> &'static str {
        match self {
            Rejection::Malformed => "malformed",
            Rejection::Algorithm => "algorithm",
            Rejection::Type => "type",
            Rejection::UnknownKey => "unknown_key",
            Rejection::Signature => "signature",
            Rejection::Claims => "claims",
            Rejection::Expired => "expired",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedAccess {
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub device_id: Option<Uuid>,
    pub client_id: ClientId,
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, thiserror::Error)]
#[error("cannot encode the access token")]
pub struct EncodeError;

pub fn encode(signer: &Signer, claims: &AccessClaims) -> Result<Secret, EncodeError> {
    let header = Header {
        alg: ALGORITHM.to_owned(),
        typ: Some(TOKEN_TYPE.to_owned()),
        kid: Some(signer.kid().to_owned()),
    };
    let header = serde_json::to_vec(&header).map_err(|_| EncodeError)?;
    let payload = serde_json::to_vec(claims).map_err(|_| EncodeError)?;
    let mut token = URL_SAFE_NO_PAD.encode(header);
    token.push('.');
    token.push_str(&URL_SAFE_NO_PAD.encode(payload));
    let signature = signer.sign(token.as_bytes());
    token.push('.');
    token.push_str(&URL_SAFE_NO_PAD.encode(signature));
    Ok(Secret::new(token))
}

pub struct Unverified<'a> {
    kid: String,
    signing_input: &'a str,
    payload: &'a str,
    signature: Vec<u8>,
}

pub fn parse(token: &str) -> Result<Unverified<'_>, Rejection> {
    if token.is_empty() || token.len() > MAX_TOKEN_LEN {
        return Err(Rejection::Malformed);
    }
    let mut parts = token.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Rejection::Malformed);
    };
    let header_bytes = URL_SAFE_NO_PAD
        .decode(header)
        .map_err(|_| Rejection::Malformed)?;
    let parsed: Header = serde_json::from_slice(&header_bytes).map_err(|_| Rejection::Malformed)?;
    if parsed.alg != ALGORITHM {
        return Err(Rejection::Algorithm);
    }
    if parsed.typ.as_deref() != Some(TOKEN_TYPE) {
        return Err(Rejection::Type);
    }
    let kid = parsed
        .kid
        .filter(|kid| is_kid(kid))
        .ok_or(Rejection::UnknownKey)?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| Rejection::Malformed)?;
    if signature.len() != SIGNATURE_LEN {
        return Err(Rejection::Signature);
    }
    Ok(Unverified {
        kid,
        signing_input: &token[..header.len() + 1 + payload.len()],
        payload,
        signature,
    })
}

impl Unverified<'_> {
    pub fn kid(&self) -> &str {
        &self.kid
    }

    pub fn verify(
        &self,
        public_key: &[u8; 32],
        issuer: &str,
        now: OffsetDateTime,
    ) -> Result<VerifiedAccess, Rejection> {
        UnparsedPublicKey::new(&ED25519, public_key)
            .verify(self.signing_input.as_bytes(), &self.signature)
            .map_err(|_| Rejection::Signature)?;
        let payload = URL_SAFE_NO_PAD
            .decode(self.payload)
            .map_err(|_| Rejection::Malformed)?;
        let claims: AccessClaims =
            serde_json::from_slice(&payload).map_err(|_| Rejection::Claims)?;
        check(&claims, issuer, now)
    }
}

fn check(
    claims: &AccessClaims,
    issuer: &str,
    now: OffsetDateTime,
) -> Result<VerifiedAccess, Rejection> {
    if claims.iss != issuer || claims.aud != AUDIENCE || claims.jti.is_empty() {
        return Err(Rejection::Claims);
    }
    let now = now.unix_timestamp();
    if claims.exp <= claims.iat || claims.iat > now.saturating_add(CLOCK_LEEWAY_SECS) {
        return Err(Rejection::Claims);
    }
    if now >= claims.exp.saturating_add(CLOCK_LEEWAY_SECS) {
        return Err(Rejection::Expired);
    }
    let uuid = |text: &str| Uuid::parse_str(text).map_err(|_| Rejection::Claims);
    let client_id = ClientId::from(claims.client_id.as_str());
    let device_id = claims.did.as_deref().map(uuid).transpose()?;
    if !client_id.is_known() || client_id.has_device() != device_id.is_some() {
        return Err(Rejection::Claims);
    }
    Ok(VerifiedAccess {
        user_id: uuid(&claims.sub)?,
        session_id: uuid(&claims.sid)?,
        device_id,
        client_id,
        expires_at: OffsetDateTime::from_unix_timestamp(claims.exp)
            .map_err(|_| Rejection::Claims)?,
    })
}

#[cfg(test)]
mod tests {
    use ring::hmac;

    use super::*;
    use crate::tokens::keys::test_signer;

    const ISSUER: &str = "https://hail.example.com";

    fn claims(now: OffsetDateTime) -> AccessClaims {
        let iat = now.unix_timestamp();
        AccessClaims {
            iss: ISSUER.to_owned(),
            sub: Uuid::now_v7().to_string(),
            aud: AUDIENCE.to_owned(),
            exp: iat + 600,
            iat,
            jti: Uuid::now_v7().to_string(),
            sid: Uuid::now_v7().to_string(),
            client_id: "hail-desktop".to_owned(),
            did: Some(Uuid::now_v7().to_string()),
        }
    }

    fn public(signer: &Signer) -> [u8; 32] {
        signer.public_key().try_into().unwrap()
    }

    fn verify(
        token: &str,
        key: &[u8; 32],
        now: OffsetDateTime,
    ) -> Result<VerifiedAccess, Rejection> {
        parse(token)?.verify(key, ISSUER, now)
    }

    fn b64(value: &serde_json::Value) -> String {
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(value).unwrap())
    }

    fn reassemble(header: &serde_json::Value, payload: &str, signature: &str) -> String {
        format!("{}.{payload}.{signature}", b64(header))
    }

    #[test]
    fn a_signed_token_round_trips_with_all_claims() {
        let signer = test_signer();
        let now = OffsetDateTime::now_utc();
        let claims = claims(now);
        let token = encode(&signer, &claims).unwrap();
        let verified = verify(token.expose(), &public(&signer), now).unwrap();
        assert_eq!(verified.user_id.to_string(), claims.sub);
        assert_eq!(verified.session_id.to_string(), claims.sid);
        assert_eq!(verified.device_id.map(|id| id.to_string()), claims.did);
        assert_eq!(verified.client_id, ClientId::Desktop);
        let parsed = parse(token.expose()).unwrap();
        assert_eq!(parsed.kid(), signer.kid());
        let header = token.expose().split('.').next().unwrap();
        let header: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).unwrap()).unwrap();
        assert_eq!(
            header,
            serde_json::json!({"alg": "EdDSA", "typ": "at+jwt", "kid": signer.kid()})
        );
    }

    #[test]
    fn changing_any_byte_of_any_part_is_rejected() {
        let signer = test_signer();
        let now = OffsetDateTime::now_utc();
        let token = encode(&signer, &claims(now)).unwrap().expose().to_owned();
        let dots: Vec<usize> = token.match_indices('.').map(|(index, _)| index).collect();
        for position in [1, dots[0] + 5, dots[1] + 3, token.len() - 5] {
            let mut bytes = token.clone().into_bytes();
            bytes[position] = if bytes[position] == b'A' { b'B' } else { b'A' };
            let tampered = String::from_utf8(bytes).unwrap();
            assert!(
                verify(&tampered, &public(&signer), now).is_err(),
                "byte {position} accepted"
            );
        }
    }

    #[test]
    fn other_algorithms_and_none_are_rejected() {
        let signer = test_signer();
        let now = OffsetDateTime::now_utc();
        let token = encode(&signer, &claims(now)).unwrap().expose().to_owned();
        let payload = token.split('.').nth(1).unwrap();
        let none = reassemble(
            &serde_json::json!({"alg": "none", "typ": "at+jwt", "kid": signer.kid()}),
            payload,
            "",
        );
        assert_eq!(
            verify(&none, &public(&signer), now).unwrap_err(),
            Rejection::Algorithm
        );

        let header =
            b64(&serde_json::json!({"alg": "HS256", "typ": "at+jwt", "kid": signer.kid()}));
        let input = format!("{header}.{payload}");
        let key = hmac::Key::new(hmac::HMAC_SHA256, signer.public_key());
        let tag = URL_SAFE_NO_PAD.encode(hmac::sign(&key, input.as_bytes()));
        let hs256 = format!("{input}.{tag}");
        assert_eq!(
            verify(&hs256, &public(&signer), now).unwrap_err(),
            Rejection::Algorithm
        );

        for alg in ["RS256", "ES256", "eddsa", "Ed25519"] {
            let other = reassemble(
                &serde_json::json!({"alg": alg, "typ": "at+jwt", "kid": signer.kid()}),
                payload,
                token.split('.').nth(2).unwrap(),
            );
            assert_eq!(
                verify(&other, &public(&signer), now).unwrap_err(),
                Rejection::Algorithm,
                "{alg}"
            );
        }
    }

    #[test]
    fn header_must_carry_the_access_token_type_and_a_kid_and_nothing_else() {
        let signer = test_signer();
        let now = OffsetDateTime::now_utc();
        let token = encode(&signer, &claims(now)).unwrap().expose().to_owned();
        let mut parts = token.split('.');
        parts.next();
        let payload = parts.next().unwrap();
        let signature = parts.next().unwrap();
        let cases = [
            (
                serde_json::json!({"alg": "EdDSA", "typ": "JWT", "kid": signer.kid()}),
                Rejection::Type,
            ),
            (
                serde_json::json!({"alg": "EdDSA", "kid": signer.kid()}),
                Rejection::Type,
            ),
            (
                serde_json::json!({"alg": "EdDSA", "typ": "at+jwt"}),
                Rejection::UnknownKey,
            ),
            (
                serde_json::json!({"alg": "EdDSA", "typ": "at+jwt", "kid": "short"}),
                Rejection::UnknownKey,
            ),
            (
                serde_json::json!({"alg": "EdDSA", "typ": "at+jwt", "kid": signer.kid(), "jku": "https://evil.example"}),
                Rejection::Malformed,
            ),
        ];
        for (header, expected) in cases {
            let forged = reassemble(&header, payload, signature);
            assert_eq!(
                verify(&forged, &public(&signer), now).unwrap_err(),
                expected,
                "{header}"
            );
        }
        assert_eq!(
            verify("a.b", &public(&signer), now).unwrap_err(),
            Rejection::Malformed
        );
        assert_eq!(
            verify(&"a".repeat(MAX_TOKEN_LEN + 1), &public(&signer), now).unwrap_err(),
            Rejection::Malformed
        );
    }

    #[test]
    fn another_key_does_not_verify_the_signature() {
        let signer = test_signer();
        let other = test_signer();
        let now = OffsetDateTime::now_utc();
        let token = encode(&signer, &claims(now)).unwrap();
        assert_eq!(
            verify(token.expose(), &public(&other), now).unwrap_err(),
            Rejection::Signature
        );
    }

    #[test]
    fn issuer_audience_and_lifetime_are_enforced_with_thirty_seconds_of_leeway() {
        let signer = test_signer();
        let now = OffsetDateTime::now_utc();
        let key = public(&signer);
        let sign = |claims: &AccessClaims| encode(&signer, claims).unwrap().expose().to_owned();

        let foreign_issuer = AccessClaims {
            iss: "https://evil.example.com".to_owned(),
            ..claims(now)
        };
        assert_eq!(
            verify(&sign(&foreign_issuer), &key, now).unwrap_err(),
            Rejection::Claims
        );
        let foreign_audience = AccessClaims {
            aud: "other-api".to_owned(),
            ..claims(now)
        };
        assert_eq!(
            verify(&sign(&foreign_audience), &key, now).unwrap_err(),
            Rejection::Claims
        );

        let valid = claims(now);
        let token = sign(&valid);
        let expiry = OffsetDateTime::from_unix_timestamp(valid.exp).unwrap();
        assert!(verify(&token, &key, expiry + time::Duration::seconds(29)).is_ok());
        assert_eq!(
            verify(&token, &key, expiry + time::Duration::seconds(30)).unwrap_err(),
            Rejection::Expired
        );

        let future = AccessClaims {
            iat: valid.iat + 31,
            exp: valid.exp + 31,
            ..claims(now)
        };
        assert_eq!(
            verify(&sign(&future), &key, now).unwrap_err(),
            Rejection::Claims
        );
        let console_with_device = AccessClaims {
            client_id: "hail-console".to_owned(),
            ..claims(now)
        };
        assert_eq!(
            verify(&sign(&console_with_device), &key, now).unwrap_err(),
            Rejection::Claims
        );
        let unknown_client = AccessClaims {
            client_id: "hail-tv".to_owned(),
            ..claims(now)
        };
        assert_eq!(
            verify(&sign(&unknown_client), &key, now).unwrap_err(),
            Rejection::Claims
        );
    }
}
