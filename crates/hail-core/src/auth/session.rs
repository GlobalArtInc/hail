use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hail_proto::Secret;
use hail_proto::auth::{
    OAuthErrorCode, RefreshTokenGrant, RevokeRequest, TokenRequest, TokenResponse, TokenType,
    TokenTypeHint,
};
use hail_proto::discovery::{EndpointName, Issuer};
use reqwest::StatusCode;
use url::Url;

use crate::auth::client::AuthClient;
use crate::auth::discovery::Server;
use crate::auth::error::AuthError;
use crate::auth::secrets::{self, SecretKey, SecretKind};

const TOKEN: &str = "token";
const REVOKE: &str = "revoke";
const REFRESH_MARGIN: Duration = Duration::from_secs(30);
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

struct Access {
    token: Secret,
    refresh_at: Instant,
}

impl Access {
    fn new(token: Secret, started: Instant, expires_in: u64) -> Access {
        let lifetime = Duration::from_secs(expires_in);
        let margin = REFRESH_MARGIN.min(lifetime / 2);
        Access {
            token,
            refresh_at: started + (lifetime - margin),
        }
    }

    fn fresh(&self, now: Instant) -> Option<Secret> {
        (now < self.refresh_at).then(|| self.token.clone())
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
    device_id: Option<String>,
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
            .field("device_id", &self.inner.device_id)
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
        device_id: Option<String>,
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
        started: Instant,
    ) -> Result<Session, AuthError> {
        let store = client.secrets();
        if let Some(device_id) = &tokens.device_id {
            let key = SecretKey::new(SecretKind::DeviceId, server.issuer());
            secrets::save(store, key, Secret::new(device_id.clone())).await?;
        }
        let key = SecretKey::new(SecretKind::RefreshToken, server.issuer());
        secrets::save(store, key, tokens.refresh_token.clone()).await?;
        let access = Access::new(tokens.access_token.clone(), started, tokens.expires_in);
        let device_id = tokens.device_id.clone();
        Session::build(
            client,
            server,
            Some(access),
            tokens.refresh_token.clone(),
            device_id,
        )
    }

    pub(crate) fn restored(
        client: AuthClient,
        server: &Server,
        refresh: Secret,
        device_id: Option<Secret>,
    ) -> Result<Session, AuthError> {
        let device_id = device_id.map(|id| id.expose().to_owned());
        Session::build(client, server, None, refresh, device_id)
    }

    pub fn issuer(&self) -> &Issuer {
        &self.inner.issuer
    }

    pub fn device_id(&self) -> Option<&str> {
        self.inner.device_id.as_deref()
    }

    pub async fn access_token(&self) -> Result<Secret, AuthError> {
        if let Some(token) = self.inner.current()? {
            return Ok(token);
        }
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move { inner.refresh_once().await })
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

    fn current(&self) -> Result<Option<Secret>, AuthError> {
        let now = self.client.clock().now();
        let state = self.state();
        if let Some(ended) = state.ended {
            return Err(ended.error());
        }
        Ok(state.access.as_ref().and_then(|access| access.fresh(now)))
    }

    async fn refresh_once(self: Arc<Self>) -> Result<Secret, AuthError> {
        let seen = self.state().attempts;
        let _flight = self.refresh_lock.lock().await;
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
        let started = self.client.clock().now();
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
