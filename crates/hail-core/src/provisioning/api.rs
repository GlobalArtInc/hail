use std::future::Future;

use hail_proto::Secret;
use hail_proto::credentials::CredentialsResponse;
use hail_proto::profile::CredentialMode;
use reqwest::StatusCode;
use url::Url;

use crate::auth::http::Reply;
use crate::auth::{AuthError, Session};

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
const ATTEMPTS: usize = 2;

#[derive(Debug)]
pub(crate) enum Fetch {
    Profile { body: String, etag: Option<String> },
    NotModified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApiFailure {
    SessionEnded,
    Unreachable,
    Refused { status: u16 },
    Invalid,
}

pub(crate) struct Api {
    session: Session,
    profile_url: Url,
    accounts_url: Url,
}

fn session_failure(error: AuthError) -> ApiFailure {
    match error {
        AuthError::SessionEnded | AuthError::SignedOut => ApiFailure::SessionEnded,
        _ => ApiFailure::Unreachable,
    }
}

fn refusal(status: StatusCode) -> ApiFailure {
    if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
        ApiFailure::Refused {
            status: status.as_u16(),
        }
    } else {
        ApiFailure::Unreachable
    }
}

fn usable_etag(reply: &Reply) -> Option<String> {
    reply
        .etag
        .as_ref()
        .filter(|tag| tag.len() <= MAX_ETAG_LEN && tag.bytes().all(|byte| byte.is_ascii_graphic()))
        .cloned()
}

fn delivered(account_id: &str, response: &CredentialsResponse) -> bool {
    response.account_id == account_id
        && response.mode == CredentialMode::Static
        && !response.auth_user.is_empty()
        && !response.password.expose().is_empty()
}

impl Api {
    pub(crate) fn new(session: Session) -> Result<Api, AuthError> {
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
        })
    }

    pub(crate) async fn profile(&self, etag: Option<&str>) -> Result<Fetch, ApiFailure> {
        let http = self.session.client().http();
        let url = &self.profile_url;
        let reply = self
            .authorized(|token| async move {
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
            status => Err(refusal(status)),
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
            .authorized(|token| async move {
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
            return Err(refusal(reply.status));
        }
        let response: CredentialsResponse =
            serde_json::from_slice(&reply.body).map_err(|_| ApiFailure::Invalid)?;
        if delivered(account_id, &response) {
            Ok(response)
        } else {
            Err(ApiFailure::Invalid)
        }
    }

    async fn authorized<'a, F, Fut>(&'a self, send: F) -> Result<Reply, ApiFailure>
    where
        F: Fn(Secret) -> Fut,
        Fut: Future<Output = Result<Reply, AuthError>> + 'a,
    {
        let mut token = self.session.access_token().await.map_err(session_failure)?;
        for _ in 0..ATTEMPTS {
            let reply = send(token.clone())
                .await
                .map_err(|_| ApiFailure::Unreachable)?;
            if reply.status != StatusCode::UNAUTHORIZED {
                return Ok(reply);
            }
            token = self
                .session
                .refresh_after_rejection(&token)
                .await
                .map_err(session_failure)?;
        }
        Err(ApiFailure::Unreachable)
    }
}
