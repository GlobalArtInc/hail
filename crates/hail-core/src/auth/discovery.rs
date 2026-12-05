use std::sync::Arc;
use std::time::Duration;

use hail_proto::discovery::{
    AuthMethod, DiscoveryDocument, EndpointName, Flow, Issuer, MethodType,
};
use hail_proto::tolerant::Tolerant;
use reqwest::StatusCode;
use url::{Host, Url};

use crate::auth::address::ServerAddress;
use crate::auth::error::{AuthError, TransportKind};
use crate::auth::http::Http;
use crate::auth::srv::{SrvLookup, SrvTarget};

pub const WELL_KNOWN_PATH: &str = "/.well-known/hail";
const ENDPOINT: &str = "discovery";
const MAX_REDIRECTS: usize = 3;
const MAX_SRV_TARGETS: usize = 3;
const HTTPS_PORT: u16 = 443;
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInFlow {
    Challenge,
    Browser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available(SignInFlow),
    NeedsNewerVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodChoice {
    pub id: Option<String>,
    pub label: Option<String>,
    pub method_type: Option<MethodType>,
    pub availability: Availability,
}

#[derive(Debug, Clone)]
pub struct Server {
    document: Arc<DiscoveryDocument>,
}

fn availability(flow: &Flow) -> Availability {
    match flow {
        Flow::Challenge => Availability::Available(SignInFlow::Challenge),
        Flow::Browser => Availability::Available(SignInFlow::Browser),
        Flow::Negotiate | Flow::Device | Flow::Unknown(_) => Availability::NeedsNewerVersion,
    }
}

impl Server {
    pub fn issuer(&self) -> &Issuer {
        &self.document.issuer
    }

    pub fn domain(&self) -> &str {
        self.document.issuer.url().host_str().unwrap_or_default()
    }

    pub fn name(&self) -> &str {
        &self.document.name
    }

    pub fn dev_mode(&self) -> bool {
        self.document.dev_mode
    }

    pub fn document(&self) -> &DiscoveryDocument {
        &self.document
    }

    pub fn methods(&self) -> Vec<MethodChoice> {
        self.document
            .auth_methods
            .iter()
            .map(|entry| match entry {
                Tolerant::Parsed(method) => MethodChoice {
                    id: Some(method.id.clone()),
                    label: Some(method.label.clone()),
                    method_type: Some(method.r#type.clone()),
                    availability: availability(&method.flow),
                },
                Tolerant::NeedsUpdate(update) => MethodChoice {
                    id: update.id.clone(),
                    label: update.label.clone(),
                    method_type: None,
                    availability: Availability::NeedsNewerVersion,
                },
            })
            .collect()
    }

    pub(crate) fn method(&self, id: &str) -> Result<&AuthMethod, AuthError> {
        self.document
            .methods()
            .find(|method| method.id == id)
            .ok_or(AuthError::UnknownMethod)
    }

    pub(crate) fn endpoint(&self, name: EndpointName) -> Result<Url, AuthError> {
        self.document
            .endpoint_url(name)
            .map_err(|error| AuthError::InvalidDiscovery(error.to_string()))
    }
}

pub(crate) fn next_location(current: &Url, location: Option<&str>) -> Result<Url, AuthError> {
    let location = location.ok_or(AuthError::InvalidResponse { endpoint: ENDPOINT })?;
    let next = current
        .join(location)
        .map_err(|_| AuthError::RedirectRefused)?;
    let downgrade = current.scheme() == "https" && next.scheme() != "https";
    if downgrade || !next.username().is_empty() || next.password().is_some() {
        return Err(AuthError::RedirectRefused);
    }
    Ok(next)
}

async fn fetch(http: &Http, origin: &Url) -> Result<Server, AuthError> {
    let mut url = origin
        .join(WELL_KNOWN_PATH)
        .map_err(|_| AuthError::InvalidAddress)?;
    for _ in 0..=MAX_REDIRECTS {
        let reply = http.get(&url, ENDPOINT).await?;
        if reply.status.is_redirection() {
            url = next_location(&url, reply.location.as_deref())?;
            continue;
        }
        if reply.status != StatusCode::OK {
            return Err(AuthError::UnexpectedStatus {
                endpoint: ENDPOINT,
                status: reply.status.as_u16(),
            });
        }
        let text = std::str::from_utf8(&reply.body)
            .map_err(|_| AuthError::InvalidResponse { endpoint: ENDPOINT })?;
        let document = DiscoveryDocument::parse(text)
            .map_err(|error| AuthError::InvalidDiscovery(error.to_string()))?;
        document
            .verify_source(&url)
            .map_err(|error| AuthError::InvalidDiscovery(error.to_string()))?;
        http.check(document.issuer.url())?;
        return Ok(Server {
            document: Arc::new(document),
        });
    }
    Err(AuthError::TooManyRedirects)
}

fn srv_origin(target: &SrvTarget) -> Result<Url, AuthError> {
    let name = target.target.strip_suffix('.').unwrap_or(&target.target);
    if name.is_empty() || target.port == 0 {
        return Err(AuthError::InvalidAddress);
    }
    let origin = match target.port {
        HTTPS_PORT => format!("https://{name}/"),
        port => format!("https://{name}:{port}/"),
    };
    let url = Url::parse(&origin).map_err(|_| AuthError::InvalidAddress)?;
    let exact =
        matches!(url.host(), Some(Host::Domain(parsed)) if parsed == name.to_ascii_lowercase());
    if !exact || url.path() != "/" {
        return Err(AuthError::InvalidAddress);
    }
    Ok(url)
}

async fn from_srv(
    http: &Http,
    srv: &dyn SrvLookup,
    domain: &str,
    first: AuthError,
) -> Result<Server, AuthError> {
    let mut targets = srv
        .lookup(&format!("_hail._tcp.{domain}."))
        .await
        .map_err(|error| AuthError::Dns(error.to_string()))?;
    targets.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then(b.weight.cmp(&a.weight))
            .then(a.target.cmp(&b.target))
    });
    let mut last = first;
    for target in targets.iter().take(MAX_SRV_TARGETS) {
        let attempt = match srv_origin(target) {
            Ok(origin) => fetch(http, &origin).await,
            Err(error) => Err(error),
        };
        match attempt {
            Ok(server) => return Ok(server),
            Err(error) => last = error,
        }
    }
    Err(last)
}

pub(crate) async fn resolve(
    http: &Http,
    srv: &dyn SrvLookup,
    address: &ServerAddress,
    deadline: Duration,
) -> Result<Server, AuthError> {
    tokio::time::timeout(deadline, resolve_unbounded(http, srv, address))
        .await
        .map_err(|_| AuthError::Transport {
            endpoint: ENDPOINT,
            kind: TransportKind::Timeout,
        })?
}

async fn resolve_unbounded(
    http: &Http,
    srv: &dyn SrvLookup,
    address: &ServerAddress,
) -> Result<Server, AuthError> {
    match address {
        ServerAddress::Origin(origin) => fetch(http, origin).await,
        ServerAddress::Email { domain } => {
            let origin =
                Url::parse(&format!("https://{domain}/")).map_err(|_| AuthError::InvalidAddress)?;
            match fetch(http, &origin).await {
                Ok(server) => Ok(server),
                Err(first) => from_srv(http, srv, domain, first).await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn a_redirect_from_https_to_http_is_refused() {
        let current = url("https://example.com/.well-known/hail");
        assert_eq!(
            next_location(&current, Some("http://hail.example.com/.well-known/hail")),
            Err(AuthError::RedirectRefused)
        );
        assert_eq!(
            next_location(&current, Some("https://hail.example.com/.well-known/hail")),
            Ok(url("https://hail.example.com/.well-known/hail"))
        );
    }

    #[test]
    fn a_redirect_with_credentials_or_without_location_is_refused() {
        let current = url("https://example.com/.well-known/hail");
        assert_eq!(
            next_location(&current, Some("https://user:pw@hail.example.com/")),
            Err(AuthError::RedirectRefused)
        );
        assert_eq!(
            next_location(&current, None),
            Err(AuthError::InvalidResponse { endpoint: ENDPOINT })
        );
    }

    #[test]
    fn srv_targets_become_https_origins() {
        let target = |name: &str, port| SrvTarget {
            priority: 0,
            weight: 0,
            port,
            target: name.to_owned(),
        };
        assert_eq!(
            srv_origin(&target("hail.example.com.", 443)),
            Ok(url("https://hail.example.com/"))
        );
        assert_eq!(
            srv_origin(&target("hail.example.com.", 8443)),
            Ok(url("https://hail.example.com:8443/"))
        );
        for refused in [
            target(".", 443),
            target("hail.example.com.", 0),
            target("evil.com/x.", 443),
            target("a@b.", 443),
        ] {
            assert_eq!(srv_origin(&refused), Err(AuthError::InvalidAddress));
        }
    }
}
