use std::fmt;
use std::net::SocketAddr;
use std::process::{Command, Stdio};
use std::sync::Arc;

use hail_proto::Secret;
use hail_proto::auth::{AuthorizeQuery, CodeChallengeMethod, ResponseType};
use hail_proto::discovery::{EndpointName, Flow};
use thiserror::Error;
use url::Url;

use crate::auth::client::AuthClient;
use crate::auth::discovery::Server;
use crate::auth::error::AuthError;
use crate::auth::loopback::{Callback, Expected, Loopback};
use crate::auth::pkce::{Pkce, random_secret};
use crate::auth::session::Session;

const ENDPOINT: &str = "authorize";

#[cfg(target_os = "macos")]
const OPENER: Option<&str> = Some("/usr/bin/open");
#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios"))))]
const OPENER: Option<&str> = Some("xdg-open");
#[cfg(any(not(unix), target_os = "ios"))]
const OPENER: Option<&str> = None;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct BrowserOpenError(pub String);

pub trait BrowserOpener: Send + Sync {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError>;

    fn available(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemBrowser;

impl BrowserOpener for SystemBrowser {
    fn available(&self) -> bool {
        OPENER.is_some()
    }

    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        let program = OPENER.ok_or_else(|| {
            BrowserOpenError("no system browser opener on this platform".to_owned())
        })?;
        let status = Command::new(program)
            .arg(url.as_str())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| BrowserOpenError(error.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(BrowserOpenError(format!("{program} exited with {status}")))
        }
    }
}

pub struct BrowserSignin {
    client: AuthClient,
    server: Server,
    loopback: Loopback,
    pkce: Pkce,
    state: Secret,
    redirect_uri: String,
    authorize_url: Url,
}

impl fmt::Debug for BrowserSignin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserSignin")
            .field("issuer", self.server.issuer())
            .field("listen_addr", &self.loopback.address())
            .finish_non_exhaustive()
    }
}

impl BrowserSignin {
    pub(crate) async fn start(
        client: AuthClient,
        server: &Server,
        method_id: &str,
    ) -> Result<BrowserSignin, AuthError> {
        let method = server.method(method_id)?;
        if !matches!(method.flow, Flow::Browser | Flow::Challenge) {
            return Err(AuthError::WrongFlow);
        }
        let authorize = server.endpoint(EndpointName::Authorize)?;
        client.http().check(&authorize)?;
        let device_id = client.device_id(server.issuer()).await?;
        let loopback = Loopback::bind().await?;
        let pkce = Pkce::generate()?;
        let state = random_secret()?;
        let redirect_uri = loopback.redirect_uri();
        let query = AuthorizeQuery {
            client_id: client.client_id().clone(),
            response_type: ResponseType::Code,
            method: method.id.clone(),
            redirect_uri: redirect_uri.clone(),
            state: state.expose().to_owned(),
            code_challenge: pkce.challenge(),
            code_challenge_method: CodeChallengeMethod::S256,
            device_id: device_id.map(|id| id.expose().to_owned()),
        };
        let encoded = AuthClient::encode(&query)?;
        drop(query);
        let mut authorize_url = authorize;
        authorize_url.set_query(Some(&encoded));
        Ok(BrowserSignin {
            client,
            server: server.clone(),
            loopback,
            pkce,
            state,
            redirect_uri,
            authorize_url,
        })
    }

    pub fn authorize_url(&self) -> &Url {
        &self.authorize_url
    }

    pub fn listen_addr(&self) -> SocketAddr {
        self.loopback.address()
    }

    pub async fn complete(self) -> Result<Session, AuthError> {
        let opener: Arc<dyn BrowserOpener> = Arc::clone(self.client.browser_opener());
        let url = self.authorize_url.clone();
        let mut opening = Some(tokio::task::spawn_blocking(move || opener.open(&url)));
        let pages = self.client.callback_pages();
        let expected = Expected {
            state: &self.state,
            issuer: self.server.issuer().as_str(),
            pages,
        };
        let receiving = self.loopback.receive(expected);
        tokio::pin!(receiving);
        let waiting = async {
            loop {
                tokio::select! {
                    received = &mut receiving => return received,
                    opened = async {
                        match opening.as_mut() {
                            Some(handle) => handle.await,
                            None => std::future::pending().await,
                        }
                    }, if opening.is_some() => {
                        opening = None;
                        opened
                            .map_err(|_| AuthError::TaskFailed)?
                            .map_err(|error| AuthError::Browser(error.0))?;
                    }
                }
            }
        };
        let callback = tokio::time::timeout(self.client.browser_timeout(), waiting)
            .await
            .map_err(|_| AuthError::BrowserTimeout)??;
        match callback {
            Callback::Code(code) => {
                self.client
                    .exchange(&self.server, code, &self.pkce, Some(self.redirect_uri))
                    .await
            }
            Callback::Refused { code, description } => Err(AuthError::OAuth {
                endpoint: ENDPOINT,
                code,
                description,
                retry_after: None,
            }),
        }
    }
}
