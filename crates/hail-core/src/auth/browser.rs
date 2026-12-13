use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hail_proto::Secret;
use hail_proto::auth::{AuthorizeQuery, CodeChallengeMethod, ResponseType};
use hail_proto::discovery::{EndpointName, Flow};
use thiserror::Error;
use tokio::sync::oneshot;
use url::Url;

use crate::auth::callback::{AppRedirect, Callback, Expected};
use crate::auth::client::AuthClient;
use crate::auth::discovery::Server;
use crate::auth::error::AuthError;
use crate::auth::loopback::Loopback;
use crate::auth::pkce::{Pkce, random_secret};
use crate::auth::session::Session;

const ENDPOINT: &str = "authorize";
const SHEET_FAILED: &str = "the app reported that its sign-in sheet failed";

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

    fn close(&self, _url: &Url) {}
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

enum Delivery {
    Url(Secret),
    Failed,
}

enum Return {
    Loopback(Loopback),
    App {
        redirect: AppRedirect,
        inbox: oneshot::Receiver<Delivery>,
    },
}

pub struct BrowserCallback {
    sender: oneshot::Sender<Delivery>,
}

impl fmt::Debug for BrowserCallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserCallback").finish_non_exhaustive()
    }
}

impl BrowserCallback {
    pub fn deliver(self, url: Secret) -> Result<(), AuthError> {
        self.sender
            .send(Delivery::Url(url))
            .map_err(|_| AuthError::Finished)
    }

    pub fn fail(self) -> Result<(), AuthError> {
        self.sender
            .send(Delivery::Failed)
            .map_err(|_| AuthError::Finished)
    }
}

struct Shown {
    opener: Arc<dyn BrowserOpener>,
    url: Url,
    ended: AtomicBool,
}

impl Shown {
    fn open(&self) -> Result<(), BrowserOpenError> {
        let opened = self.opener.open(&self.url);
        if opened.is_ok() && self.ended.load(Ordering::SeqCst) {
            self.opener.close(&self.url);
        }
        opened
    }
}

struct Closing(Arc<Shown>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.ended.store(true, Ordering::SeqCst);
        self.0.opener.close(&self.0.url);
    }
}

pub struct BrowserSignin {
    client: AuthClient,
    server: Server,
    returns: Return,
    callback: Option<BrowserCallback>,
    pkce: Pkce,
    state: Secret,
    redirect_uri: String,
    authorize_url: Url,
}

impl fmt::Debug for BrowserSignin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserSignin")
            .field("issuer", self.server.issuer())
            .field("redirect_uri", &self.redirect_uri)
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
        let (returns, callback, redirect_uri) = match client.app_redirect() {
            None => {
                let loopback = Loopback::bind().await?;
                let redirect_uri = loopback.redirect_uri();
                (Return::Loopback(loopback), None, redirect_uri)
            }
            Some(redirect) => {
                let (sender, inbox) = oneshot::channel();
                let returns = Return::App {
                    redirect: redirect.clone(),
                    inbox,
                };
                let callback = BrowserCallback { sender };
                (returns, Some(callback), redirect.uri().to_owned())
            }
        };
        let pkce = Pkce::generate()?;
        let state = random_secret()?;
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
            returns,
            callback,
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
        match &self.returns {
            Return::Loopback(loopback) => loopback.address(),
            Return::App { .. } => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        }
    }

    pub fn take_callback(&mut self) -> Option<BrowserCallback> {
        self.callback.take()
    }

    pub async fn complete(self) -> Result<Session, AuthError> {
        let BrowserSignin {
            client,
            server,
            returns,
            callback,
            pkce,
            state,
            redirect_uri,
            authorize_url,
        } = self;
        drop(callback);
        let shown = Arc::new(Shown {
            opener: Arc::clone(client.browser_opener()),
            url: authorize_url,
            ended: AtomicBool::new(false),
        });
        let closing = Closing(Arc::clone(&shown));
        let mut opening = Some(tokio::task::spawn_blocking(move || shown.open()));
        let expected = Expected {
            state: &state,
            issuer: server.issuer().as_str(),
        };
        let pages = client.callback_pages();
        let receiving = async {
            match returns {
                Return::Loopback(loopback) => loopback.receive(&expected, pages).await,
                Return::App { redirect, inbox } => match inbox.await {
                    Ok(Delivery::Url(received)) => redirect
                        .evaluate(received.expose(), &expected)
                        .map_err(AuthError::from),
                    Ok(Delivery::Failed) => Err(AuthError::Browser(SHEET_FAILED.to_owned())),
                    Err(_) => Err(AuthError::TaskFailed),
                },
            }
        };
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
        let waited = tokio::time::timeout(client.browser_timeout(), waiting).await;
        drop(closing);
        let callback = waited.map_err(|_| AuthError::BrowserTimeout)??;
        match callback {
            Callback::Code(code) => {
                client
                    .exchange(&server, code, &pkce, Some(redirect_uri))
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
