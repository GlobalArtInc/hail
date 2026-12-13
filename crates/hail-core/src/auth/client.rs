use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use hail_proto::Secret;
use hail_proto::auth::{AuthorizationCodeGrant, ClientId, FormBody, TokenRequest};
use hail_proto::capabilities::Capability;
use hail_proto::client::ClientInfo;
use hail_proto::discovery::Issuer;

use crate::auth::access::Started;
use crate::auth::address::ServerAddress;
use crate::auth::browser::{BrowserOpener, BrowserSignin, SystemBrowser};
use crate::auth::callback::AppRedirect;
use crate::auth::challenge::ChallengeSignin;
use crate::auth::clock::{Clock, SystemClock};
use crate::auth::discovery::{self, Server};
use crate::auth::error::AuthError;
use crate::auth::http::Http;
use crate::auth::pkce::Pkce;
use crate::auth::secrets::{self, SecretKey, SecretKind, SecretStore};
use crate::auth::session::{self, Session};
use crate::auth::srv::{SrvLookup, SystemSrv};

const MIN_BROWSER_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_BROWSER_TIMEOUT: Duration = Duration::from_secs(3600);
const CORE_CAPABILITIES: [Capability; 1] = [Capability::Edge];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Tls,
    TlsOrLoopbackHttp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackPages {
    pub success: String,
    pub failure: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RedirectMode {
    #[default]
    Loopback,
    App {
        uri: String,
    },
}

#[derive(Debug, Clone)]
pub struct AuthConfig {
    pub client_id: ClientId,
    pub client_info: ClientInfo,
    pub transport: Transport,
    pub callback_pages: CallbackPages,
    pub browser_timeout: Duration,
    pub redirect: RedirectMode,
}

#[derive(Clone)]
pub struct AuthDeps {
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
    pub browser: Arc<dyn BrowserOpener>,
    pub srv: Arc<dyn SrvLookup>,
}

impl AuthDeps {
    pub fn system(secrets: Arc<dyn SecretStore>) -> AuthDeps {
        AuthDeps {
            secrets,
            clock: Arc::new(SystemClock),
            browser: Arc::new(SystemBrowser),
            srv: Arc::new(SystemSrv),
        }
    }
}

struct ClientInner {
    config: AuthConfig,
    deps: AuthDeps,
    http: Http,
    app_redirect: Option<AppRedirect>,
}

#[derive(Clone)]
pub struct AuthClient {
    inner: Arc<ClientInner>,
}

impl fmt::Debug for AuthClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthClient")
            .field("client_id", &self.inner.config.client_id)
            .field("transport", &self.inner.config.transport)
            .field("redirect", &self.inner.config.redirect)
            .finish_non_exhaustive()
    }
}

impl AuthClient {
    pub fn new(mut config: AuthConfig, deps: AuthDeps) -> Result<AuthClient, AuthError> {
        for capability in CORE_CAPABILITIES {
            if !config.client_info.caps.contains(&capability) {
                config.client_info.caps.push(capability);
            }
        }
        if !config.client_id.is_known() {
            return Err(AuthError::InvalidConfig("client_id is not a Hail client"));
        }
        if !(MIN_BROWSER_TIMEOUT..=MAX_BROWSER_TIMEOUT).contains(&config.browser_timeout) {
            return Err(AuthError::InvalidConfig(
                "browser_timeout must be between 1 second and 1 hour",
            ));
        }
        let app_redirect = match &config.redirect {
            RedirectMode::Loopback => None,
            RedirectMode::App { uri } => Some(AppRedirect::parse(uri)?),
        };
        let http = Http::new(config.transport, &config.client_info)?;
        Ok(AuthClient {
            inner: Arc::new(ClientInner {
                config,
                deps,
                http,
                app_redirect,
            }),
        })
    }

    pub async fn discover(&self, input: &str) -> Result<Server, AuthError> {
        let address = ServerAddress::parse(input)?;
        discovery::resolve(
            &self.inner.http,
            self.inner.deps.srv.as_ref(),
            &address,
            discovery::DEADLINE,
        )
        .await
    }

    pub fn challenge(
        &self,
        server: &Server,
        method_id: &str,
    ) -> Result<ChallengeSignin, AuthError> {
        ChallengeSignin::new(self.clone(), server, method_id)
    }

    pub async fn browser(
        &self,
        server: &Server,
        method_id: &str,
    ) -> Result<BrowserSignin, AuthError> {
        BrowserSignin::start(self.clone(), server, method_id).await
    }

    pub async fn restore(&self, server: &Server) -> Result<Option<Session>, AuthError> {
        let key = SecretKey::new(SecretKind::RefreshToken, server.issuer());
        let Some(refresh) = secrets::load(&self.inner.deps.secrets, key).await? else {
            return Ok(None);
        };
        let device_id = self.device_id(server.issuer()).await?;
        Session::restored(self.clone(), server, refresh, device_id).map(Some)
    }

    pub fn reset_connections(&self) -> Result<(), AuthError> {
        self.inner.http.reset_connections()
    }

    pub(crate) fn http(&self) -> &Http {
        &self.inner.http
    }

    pub(crate) fn client_id(&self) -> &ClientId {
        &self.inner.config.client_id
    }

    pub(crate) fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.inner.deps.secrets
    }

    pub(crate) fn clock(&self) -> &Arc<dyn Clock> {
        &self.inner.deps.clock
    }

    pub fn browser_available(&self) -> bool {
        self.inner.deps.browser.available()
    }

    pub(crate) fn browser_opener(&self) -> &Arc<dyn BrowserOpener> {
        &self.inner.deps.browser
    }

    pub(crate) fn app_redirect(&self) -> Option<&AppRedirect> {
        self.inner.app_redirect.as_ref()
    }

    pub(crate) fn callback_pages(&self) -> &CallbackPages {
        &self.inner.config.callback_pages
    }

    pub(crate) fn browser_timeout(&self) -> Duration {
        self.inner.config.browser_timeout
    }

    pub(crate) fn capabilities(&self) -> &[Capability] {
        &self.inner.config.client_info.caps
    }

    pub(crate) async fn device_id(&self, issuer: &Issuer) -> Result<Option<Secret>, AuthError> {
        let key = SecretKey::new(SecretKind::DeviceId, issuer);
        Ok(secrets::load(&self.inner.deps.secrets, key).await?)
    }

    pub(crate) async fn exchange(
        &self,
        server: &Server,
        code: Secret,
        pkce: &Pkce,
        redirect_uri: Option<String>,
    ) -> Result<Session, AuthError> {
        let request = TokenRequest::AuthorizationCode(AuthorizationCodeGrant {
            client_id: self.client_id().clone(),
            code,
            code_verifier: pkce.verifier().clone(),
            redirect_uri,
        });
        let started = Started::now(self.clock().as_ref());
        let tokens = session::request_tokens(self, server, &request).await?;
        drop(request);
        Session::signed_in(self.clone(), server, tokens, started).await
    }

    pub(crate) fn encode(request: &impl FormBody) -> Result<zeroize::Zeroizing<String>, AuthError> {
        request
            .to_form()
            .map(zeroize::Zeroizing::new)
            .map_err(|_| AuthError::Unencodable)
    }
}

#[cfg(test)]
mod tests {
    use hail_proto::device::Platform;

    use super::*;
    use crate::auth::MemorySecretStore;

    fn client(caps: Vec<Capability>) -> AuthClient {
        let config = AuthConfig {
            client_id: ClientId::Desktop,
            client_info: ClientInfo {
                app: "hail-desktop".to_owned(),
                version: "1.0.0".to_owned(),
                core: "1.0.0".to_owned(),
                platform: Platform::Macos,
                caps,
            },
            transport: Transport::Tls,
            callback_pages: CallbackPages {
                success: "signed in".to_owned(),
                failure: "not signed in".to_owned(),
            },
            browser_timeout: MIN_BROWSER_TIMEOUT,
            redirect: RedirectMode::Loopback,
        };
        let deps = AuthDeps::system(Arc::new(MemorySecretStore::new()));
        AuthClient::new(config, deps).unwrap()
    }

    #[test]
    fn every_host_advertises_the_edge_once_in_the_header_and_the_plan() {
        for caps in [Vec::new(), vec![Capability::Edge]] {
            let client = client(caps);
            assert_eq!(client.capabilities(), [Capability::Edge]);
            let header = client.inner.config.client_info.to_header().unwrap();
            assert!(header.contains("caps=(edge)"), "{header}");
        }
        assert_eq!(
            client(vec![Capability::Ice]).capabilities(),
            [Capability::Ice, Capability::Edge]
        );
    }
}
