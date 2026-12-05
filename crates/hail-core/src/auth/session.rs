use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hail_proto::Secret;
use hail_proto::auth::{
    OAuthErrorCode, RefreshTokenGrant, RevokeRequest, TokenRequest, TokenResponse, TokenType,
    TokenTypeHint,
};
use hail_proto::discovery::{EndpointName, Issuer};
use reqwest::StatusCode;
use url::Url;

use crate::auth::access::{Access, Started};
use crate::auth::client::AuthClient;
use crate::auth::discovery::Server;
use crate::auth::error::AuthError;
use crate::auth::secrets::{self, SecretKey, SecretKind};

const TOKEN: &str = "token";
const REVOKE: &str = "revoke";
const MAX_EXPIRES_IN: u64 = 86_400;

pub(crate) async fn request_tokens(
    client: &AuthClient,
    server: &Server,
    request: &TokenRequest,
) -> Result<TokenResponse, AuthError> {
    post_tokens(client, &server.endpoint(EndpointName::Token)?, request).await
}

async fn post_tokens(
    client: &AuthClient,
    url: &Url,
    request: &TokenRequest,
) -> Result<TokenResponse, AuthError> {
    let form = AuthClient::encode(request)?;
    let reply = client.http().post_form(url, TOKEN, form).await?;
    let tokens: TokenResponse = reply.oauth(TOKEN)?;
    let usable = tokens.token_type == TokenType::Bearer
        && (1..=MAX_EXPIRES_IN).contains(&tokens.expires_in)
        && !tokens.access_token.expose().is_empty()
        && !tokens.refresh_token.expose().is_empty();
    if usable {
        Ok(tokens)
    } else {
        Err(AuthError::UnsupportedToken)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    SignedOut,
    ByServer,
}

impl Ended {
    fn error(self) -> AuthError {
        match self {
            Self::SignedOut => AuthError::SignedOut,
            Self::ByServer => AuthError::SessionEnded,
        }
    }
}

struct State {
    access: Option<Access>,
    refresh: Option<Secret>,
    ended: Option<Ended>,
    attempts: u64,
    last_error: Option<AuthError>,
}

struct SessionInner {
    client: AuthClient,
    issuer: Issuer,
    token_url: Url,
    revoke_url: Url,
    device_id: Option<Secret>,
    refresh_lock: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct Session {
    inner: Arc<SessionInner>,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.inner.state();
        f.debug_struct("Session")
            .field("issuer", &self.inner.issuer)
            .field("device_id", &self.device_id())
            .field("has_access_token", &state.access.is_some())
            .field("ended", &state.ended)
            .finish()
    }
}

impl Session {
    fn build(
        client: AuthClient,
        server: &Server,
        access: Option<Access>,
        refresh: Secret,
        device_id: Option<Secret>,
    ) -> Result<Session, AuthError> {
        Ok(Session {
            inner: Arc::new(SessionInner {
                issuer: server.issuer().clone(),
                token_url: server.endpoint(EndpointName::Token)?,
                revoke_url: server.endpoint(EndpointName::Revoke)?,
                device_id,
                refresh_lock: tokio::sync::Mutex::new(()),
                state: Mutex::new(State {
                    access,
                    refresh: Some(refresh),
                    ended: None,
                    attempts: 0,
                    last_error: None,
                }),
                client,
            }),
        })
    }

    pub(crate) async fn signed_in(
        client: AuthClient,
        server: &Server,
        tokens: TokenResponse,
        started: Started,
    ) -> Result<Session, AuthError> {
        let access = Access::new(tokens.access_token.clone(), started, tokens.expires_in);
        let session = Session::build(
            client,
            server,
            Some(access),
            tokens.refresh_token.clone(),
            tokens.device_id.clone().map(Secret::new),
        )?;
        if let Err(error) = session.inner.persist().await {
            let _abandoned = session.inner.revoke(tokens.refresh_token.clone()).await;
            return Err(error);
        }
        Ok(session)
    }

    pub(crate) fn restored(
        client: AuthClient,
        server: &Server,
        refresh: Secret,
        device_id: Option<Secret>,
    ) -> Result<Session, AuthError> {
        Session::build(client, server, None, refresh, device_id)
    }

    pub fn issuer(&self) -> &Issuer {
        &self.inner.issuer
    }

    pub fn device_id(&self) -> Option<&str> {
        self.inner.device_id.as_ref().map(Secret::expose)
    }

    pub(crate) fn client(&self) -> &AuthClient {
        &self.inner.client
    }

    pub async fn access_token(&self) -> Result<Secret, AuthError> {
        if let Some(token) = self.inner.current()? {
            return Ok(token);
        }
        self.refresh_once(None).await
    }

    pub async fn refresh_after_rejection(&self, rejected: &Secret) -> Result<Secret, AuthError> {
        self.refresh_once(Some(rejected.clone())).await
    }

    async fn refresh_once(&self, rejected: Option<Secret>) -> Result<Secret, AuthError> {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move { inner.refresh_once(rejected).await })
            .await
            .map_err(|_| AuthError::TaskFailed)?
    }

    pub async fn sign_out(&self) -> Result<(), AuthError> {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move { inner.sign_out().await })
            .await
            .map_err(|_| AuthError::TaskFailed)?
    }
}

impl SessionInner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn refresh_key(&self) -> SecretKey {
        SecretKey::new(SecretKind::RefreshToken, &self.issuer)
    }

    async fn persist(&self) -> Result<(), AuthError> {
        let (refresh, device_id) = {
            let state = self.state();
            (state.refresh.clone(), self.device_id.clone())
        };
        let store = self.client.secrets();
        if let Some(device_id) = device_id {
            let key = SecretKey::new(SecretKind::DeviceId, &self.issuer);
            secrets::save(store, key, device_id).await?;
        }
        let refresh = refresh.ok_or(AuthError::SignedOut)?;
        secrets::save(store, self.refresh_key(), refresh).await?;
        Ok(())
    }

    fn current(&self) -> Result<Option<Secret>, AuthError> {
        let now = Started::now(self.client.clock().as_ref());
        let state = self.state();
        if let Some(ended) = state.ended {
            return Err(ended.error());
        }
        Ok(state.access.as_ref().and_then(|access| access.fresh(now)))
    }

    fn discard(&self, rejected: &Secret) {
        let mut state = self.state();
        if state
            .access
            .as_ref()
            .is_some_and(|access| access.is(rejected))
        {
            state.access = None;
        }
    }

    async fn refresh_once(self: Arc<Self>, rejected: Option<Secret>) -> Result<Secret, AuthError> {
        let seen = self.state().attempts;
        let _flight = self.refresh_lock.lock().await;
        if let Some(rejected) = &rejected {
            self.discard(rejected);
        }
        if let Some(token) = self.current()? {
            return Ok(token);
        }
        {
            let state = self.state();
            if state.attempts != seen
                && let Some(error) = &state.last_error
            {
                return Err(error.clone());
            }
        }
        self.refresh().await
    }

    async fn refresh(&self) -> Result<Secret, AuthError> {
        let refresh = self.state().refresh.clone().ok_or(AuthError::SignedOut)?;
        let request = TokenRequest::RefreshToken(RefreshTokenGrant {
            client_id: self.client.client_id().clone(),
            refresh_token: refresh,
        });
        let started = Started::now(self.client.clock().as_ref());
        let outcome = post_tokens(&self.client, &self.token_url, &request).await;
        drop(request);
        match outcome {
            Ok(tokens) => {
                let saved = secrets::save(
                    self.client.secrets(),
                    self.refresh_key(),
                    tokens.refresh_token.clone(),
                )
                .await;
                let token = tokens.access_token.clone();
                {
                    let mut state = self.state();
                    state.attempts += 1;
                    state.last_error = None;
                    state.access = Some(Access::new(
                        tokens.access_token.clone(),
                        started,
                        tokens.expires_in,
                    ));
                    state.refresh = Some(tokens.refresh_token.clone());
                }
                saved?;
                Ok(token)
            }
            Err(AuthError::OAuth {
                code: OAuthErrorCode::InvalidGrant,
                ..
            }) => {
                {
                    let mut state = self.state();
                    state.attempts += 1;
                    state.ended = Some(Ended::ByServer);
                    state.access = None;
                    state.refresh = None;
                    state.last_error = Some(AuthError::SessionEnded);
                }
                secrets::delete(self.client.secrets(), self.refresh_key()).await?;
                Err(AuthError::SessionEnded)
            }
            Err(error) => {
                let mut state = self.state();
                state.attempts += 1;
                state.last_error = Some(error.clone());
                Err(error)
            }
        }
    }

    async fn revoke(&self, token: Secret) -> Result<(), AuthError> {
        let request = RevokeRequest {
            client_id: self.client.client_id().clone(),
            token,
            token_type_hint: Some(TokenTypeHint::RefreshToken),
        };
        let form = AuthClient::encode(&request)?;
        drop(request);
        let reply = self
            .client
            .http()
            .post_form(&self.revoke_url, REVOKE, form)
            .await?;
        if reply.status == StatusCode::OK {
            Ok(())
        } else {
            Err(reply.failure(REVOKE))
        }
    }

    async fn sign_out(&self) -> Result<(), AuthError> {
        let _flight = self.refresh_lock.lock().await;
        let refresh = {
            let mut state = self.state();
            if state.ended.is_some() {
                return Ok(());
            }
            state.ended = Some(Ended::SignedOut);
            state.access = None;
            state.refresh.take()
        };
        let revoked = match refresh {
            Some(token) => self.revoke(token).await,
            None => Ok(()),
        };
        secrets::delete(self.client.secrets(), self.refresh_key()).await?;
        revoked
    }
}
