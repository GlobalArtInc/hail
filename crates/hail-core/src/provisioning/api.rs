use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use hail_proto::Secret;
use hail_proto::credentials::CredentialsResponse;
use hail_proto::problem::Problem;
use hail_proto::profile::CredentialMode;
use reqwest::StatusCode;
use url::Url;

use crate::auth::http::Reply;
use crate::auth::{AuthError, Session};
use crate::provisioning::rejection::{Channel, Rejections};

pub(crate) const EVENTS_PATH: &str = "/api/v1/events";
const PROFILE_PATH: &str = "/api/v1/me/profile";
const ACCOUNTS_PATH: &str = "/api/v1/me/accounts";
const CREDENTIALS_SEGMENT: &str = "credentials";
const PROFILE: &str = "profile";
const CREDENTIALS: &str = "credentials";
const MAX_PROFILE_BYTES: usize = 1024 * 1024;
const MAX_CREDENTIALS_BYTES: usize = 16 * 1024;
const MAX_ETAG_LEN: usize = 256;
const EMPTY_OBJECT: &str = "{}";
const REFUSALS: [(StatusCode, &str); 4] = [
    (StatusCode::NOT_FOUND, "account_not_found"),
    (StatusCode::CONFLICT, "credential_mode_unsupported"),
    (StatusCode::CONFLICT, "no_credentials"),
    (StatusCode::CONFLICT, "account_unusable"),
];

#[derive(Debug)]
pub(crate) enum Fetch {
    Profile { body: String, etag: Option<String> },
    NotModified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApiFailure {
    SessionEnded,
    Unreachable { retry_after: Option<Duration> },
    Rejected { status: u16 },
    Refused { status: u16 },
    Invalid,
}

const UNREACHABLE: ApiFailure = ApiFailure::Unreachable { retry_after: None };

pub(crate) struct Api {
    session: Session,
    rejections: Arc<Rejections>,
    profile_url: Url,
    accounts_url: Url,
}

fn session_failure(error: AuthError) -> ApiFailure {
    match error {
        AuthError::SessionEnded | AuthError::SignedOut => ApiFailure::SessionEnded,
        _ => UNREACHABLE,
    }
}

fn failure(status: StatusCode, retry_after: Option<Duration>, body: &[u8]) -> ApiFailure {
    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return ApiFailure::Unreachable { retry_after };
    }
    let code = serde_json::from_slice::<Problem>(body)
        .ok()
        .and_then(|problem| problem.code);
    let refused = code.is_some_and(|code| {
        REFUSALS
            .iter()
            .any(|(refusal, known)| *refusal == status && *known == code)
    });
    let status = status.as_u16();
    if refused {
        ApiFailure::Refused { status }
    } else {
        ApiFailure::Rejected { status }
    }
}

fn reply_failure(reply: &Reply) -> ApiFailure {
    failure(reply.status, reply.retry_after, &reply.body)
}

fn usable_etag(reply: &Reply) -> Option<String> {
    reply
        .etag
        .as_ref()
        .filter(|tag| tag.len() <= MAX_ETAG_LEN && tag.bytes().all(|byte| byte.is_ascii_graphic()))
        .cloned()
}

fn authenticated(reply: &Reply) -> bool {
    reply.status.is_success()
        || reply.status == StatusCode::NOT_MODIFIED
        || matches!(reply_failure(reply), ApiFailure::Refused { .. })
}

fn delivered(account_id: &str, response: &CredentialsResponse) -> bool {
    response.account_id == account_id
        && response.mode == CredentialMode::Static
        && !response.auth_user.is_empty()
        && !response.password.expose().is_empty()
}

impl Api {
    pub(crate) fn new(session: Session, rejections: Arc<Rejections>) -> Result<Api, AuthError> {
        let base = session.issuer().url();
        let join = |path: &str| {
            base.join(path).map_err(|_| {
                AuthError::InvalidDiscovery("the issuer cannot carry API paths".into())
            })
        };
        Ok(Api {
            profile_url: join(PROFILE_PATH)?,
            accounts_url: join(ACCOUNTS_PATH)?,
            session,
            rejections,
        })
    }

    pub(crate) async fn profile(&self, etag: Option<&str>) -> Result<Fetch, ApiFailure> {
        let http = self.session.client().http();
        let url = &self.profile_url;
        let reply = self
            .authorized(Channel::Profile, |token| async move {
                http.get_api(url, PROFILE, &token, etag, MAX_PROFILE_BYTES)
                    .await
            })
            .await?;
        match reply.status {
            StatusCode::OK => {
                let body = std::str::from_utf8(&reply.body).map_err(|_| ApiFailure::Invalid)?;
                Ok(Fetch::Profile {
                    body: body.to_owned(),
                    etag: usable_etag(&reply),
                })
            }
            StatusCode::NOT_MODIFIED => Ok(Fetch::NotModified),
            _ => Err(reply_failure(&reply)),
        }
    }

    pub(crate) async fn credentials(
        &self,
        account_id: &str,
    ) -> Result<CredentialsResponse, ApiFailure> {
        let mut url = self.accounts_url.clone();
        url.path_segments_mut()
            .map_err(|_| ApiFailure::Invalid)?
            .push(account_id)
            .push(CREDENTIALS_SEGMENT);
        let http = self.session.client().http();
        let url = &url;
        let reply = self
            .authorized(Channel::Credentials, |token| async move {
                http.post_api(
                    url,
                    CREDENTIALS,
                    &token,
                    EMPTY_OBJECT,
                    MAX_CREDENTIALS_BYTES,
                )
                .await
            })
            .await?;
        if reply.status != StatusCode::OK {
            return Err(reply_failure(&reply));
        }
        let response: CredentialsResponse =
            serde_json::from_slice(&reply.body).map_err(|_| ApiFailure::Invalid)?;
        if delivered(account_id, &response) {
            Ok(response)
        } else {
            Err(ApiFailure::Invalid)
        }
    }

    async fn authorized<'a, F, Fut>(
        &'a self,
        channel: Channel,
        send: F,
    ) -> Result<Reply, ApiFailure>
    where
        F: Fn(Secret) -> Fut,
        Fut: Future<Output = Result<Reply, AuthError>> + 'a,
    {
        let token = self.session.access_token().await.map_err(session_failure)?;
        let reply = send(token.clone()).await.map_err(|_| UNREACHABLE)?;
        if reply.status != StatusCode::UNAUTHORIZED {
            return Ok(self.answered(channel, reply));
        }
        if !self.rejections.may_refresh() {
            self.rejections.rejected(channel);
            return Err(UNREACHABLE);
        }
        let token = self
            .session
            .refresh_after_rejection(&token)
            .await
            .map_err(session_failure)?;
        self.rejections.rejected(channel);
        let reply = send(token).await.map_err(|_| UNREACHABLE)?;
        if reply.status == StatusCode::UNAUTHORIZED {
            return Err(UNREACHABLE);
        }
        Ok(self.answered(channel, reply))
    }

    fn answered(&self, channel: Channel, reply: Reply) -> Reply {
        if authenticated(&reply) {
            self.rejections.accepted(channel);
        }
        reply
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn classify(status: u16, code: Option<&str>) -> ApiFailure {
        let body = match code {
            Some(code) => json!({ "type": "about:blank", "status": status, "code": code }),
            None => json!({ "error": "blocked" }),
        };
        failure(
            StatusCode::from_u16(status).unwrap(),
            Some(Duration::from_secs(7)),
            body.to_string().as_bytes(),
        )
    }

    #[test]
    fn only_the_documented_account_refusals_count_as_refused() {
        for (status, code) in [
            (404, "account_not_found"),
            (409, "credential_mode_unsupported"),
            (409, "no_credentials"),
            (409, "account_unusable"),
        ] {
            assert_eq!(classify(status, Some(code)), ApiFailure::Refused { status });
        }
        for (status, code) in [
            (404, None),
            (404, Some("no_credentials")),
            (409, Some("account_not_found")),
            (400, Some("invalid_body")),
            (403, Some("console_forbidden")),
            (408, Some("body_timeout")),
            (413, None),
        ] {
            assert_eq!(classify(status, code), ApiFailure::Rejected { status });
        }
    }

    fn reply(status: u16, code: &str) -> Reply {
        Reply {
            status: StatusCode::from_u16(status).unwrap(),
            location: None,
            retry_after: None,
            etag: None,
            body: zeroize::Zeroizing::new(
                json!({ "type": "about:blank", "status": status, "code": code })
                    .to_string()
                    .into_bytes(),
            ),
        }
    }

    #[test]
    fn answers_and_documented_refusals_show_the_token_was_accepted() {
        for (status, code) in [(200, ""), (304, ""), (404, "account_not_found")] {
            assert!(authenticated(&reply(status, code)), "{status}");
        }
        for (status, code) in [(403, "forbidden"), (404, ""), (429, ""), (502, "")] {
            assert!(!authenticated(&reply(status, code)), "{status}");
        }
    }

    #[test]
    fn busy_and_failing_servers_are_unreachable_with_their_retry_after() {
        for status in [429, 500, 503] {
            assert_eq!(
                classify(status, Some("unavailable")),
                ApiFailure::Unreachable {
                    retry_after: Some(Duration::from_secs(7))
                }
            );
        }
    }
}
