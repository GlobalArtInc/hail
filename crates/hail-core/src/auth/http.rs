use std::error::Error as _;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use hail_proto::Secret;
use hail_proto::auth::OAuthError;
use hail_proto::client::{ClientInfo, HEADER_NAME};
use reqwest::header::{
    ACCEPT, AUTHORIZATION, CONTENT_TYPE, ETAG, HeaderValue, IF_NONE_MATCH, LOCATION, RETRY_AFTER,
};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, StatusCode};
use rustls::pki_types::CertificateDer;
use serde::de::DeserializeOwned;
use url::{Host, Url};
use zeroize::Zeroizing;

use crate::auth::client::Transport;
use crate::auth::error::{AuthError, TransportKind};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";
const BEARER: &str = "Bearer ";

pub(crate) struct Http {
    client: Client,
    transport: Transport,
    trust_anchors: usize,
    hail_client: HeaderValue,
    tls: Arc<rustls::ClientConfig>,
}

pub(crate) struct Reply {
    pub(crate) status: StatusCode,
    pub(crate) location: Option<String>,
    pub(crate) retry_after: Option<Duration>,
    pub(crate) etag: Option<String>,
    pub(crate) body: Zeroizing<Vec<u8>>,
}

pub(crate) fn bearer(token: &Secret) -> Result<HeaderValue, AuthError> {
    let mut text = Zeroizing::new(String::with_capacity(BEARER.len() + token.expose().len()));
    text.push_str(BEARER);
    text.push_str(token.expose());
    let mut value = HeaderValue::from_str(&text).map_err(|_| AuthError::UnsupportedToken)?;
    value.set_sensitive(true);
    Ok(value)
}

fn tls_config(
    extra_roots: Vec<CertificateDer<'static>>,
) -> Result<(rustls::ClientConfig, usize), AuthError> {
    let loaded = rustls_native_certs::load_native_certs();
    let mut roots = rustls::RootCertStore::empty();
    let (native, _unparsable) = roots.add_parsable_certificates(loaded.certs);
    let (extra, _unparsable) = roots.add_parsable_certificates(extra_roots);
    let added = native + extra;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| AuthError::InvalidConfig("the TLS configuration cannot be built"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok((config, added))
}

pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(address)) => IpAddr::V4(address).is_loopback(),
        Some(Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
        None => false,
    }
}

fn is_tls(error: &(dyn std::error::Error + 'static)) -> bool {
    if error.downcast_ref::<rustls::Error>().is_some() {
        return true;
    }
    if let Some(inner) = error
        .downcast_ref::<std::io::Error>()
        .and_then(std::io::Error::get_ref)
    {
        return is_tls(inner);
    }
    error.source().is_some_and(is_tls)
}

fn classify(error: &reqwest::Error) -> TransportKind {
    if error.is_timeout() {
        TransportKind::Timeout
    } else if error.source().is_some_and(is_tls) {
        TransportKind::Tls
    } else if error.is_connect() {
        TransportKind::Connect
    } else {
        TransportKind::Protocol
    }
}

impl Http {
    pub(crate) fn new(transport: Transport, client_info: &ClientInfo) -> Result<Http, AuthError> {
        Http::build(transport, client_info, Vec::new())
    }

    #[cfg(test)]
    pub(crate) fn with_roots(
        transport: Transport,
        client_info: &ClientInfo,
        extra_roots: Vec<CertificateDer<'static>>,
    ) -> Result<Http, AuthError> {
        Http::build(transport, client_info, extra_roots)
    }

    fn build(
        transport: Transport,
        client_info: &ClientInfo,
        extra_roots: Vec<CertificateDer<'static>>,
    ) -> Result<Http, AuthError> {
        let header = client_info
            .to_header()
            .map_err(|_| AuthError::InvalidConfig("client_info cannot be encoded"))?;
        let hail_client = HeaderValue::from_str(&header)
            .map_err(|_| AuthError::InvalidConfig("client_info cannot be encoded"))?;
        let (tls, trust_anchors) = tls_config(extra_roots)?;
        let tls = Arc::new(tls);
        let client = Client::builder()
            .use_preconfigured_tls(rustls::ClientConfig::clone(&tls))
            .https_only(transport == Transport::Tls)
            .redirect(Policy::none())
            .referer(false)
            .no_proxy()
            .http1_only()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| AuthError::InvalidConfig("the HTTP client cannot be built"))?;
        Ok(Http {
            client,
            transport,
            trust_anchors,
            hail_client,
            tls,
        })
    }

    pub(crate) fn hail_client(&self) -> &HeaderValue {
        &self.hail_client
    }

    pub(crate) fn tls(&self) -> Arc<rustls::ClientConfig> {
        Arc::clone(&self.tls)
    }

    pub(crate) fn check(&self, url: &Url) -> Result<(), AuthError> {
        let allowed = match url.scheme() {
            "https" => true,
            "http" => self.transport == Transport::TlsOrLoopbackHttp && is_loopback(url),
            _ => false,
        };
        if !allowed || !url.username().is_empty() || url.password().is_some() {
            return Err(AuthError::InsecureUrl);
        }
        if url.scheme() == "https" && self.trust_anchors == 0 {
            return Err(AuthError::NoTrustAnchors);
        }
        Ok(())
    }

    pub(crate) async fn get(&self, url: &Url, endpoint: &'static str) -> Result<Reply, AuthError> {
        self.check(url)?;
        let request = self.client.get(url.clone()).header(ACCEPT, JSON);
        self.send(request, endpoint, MAX_RESPONSE_BYTES).await
    }

    pub(crate) async fn get_api(
        &self,
        url: &Url,
        endpoint: &'static str,
        token: &Secret,
        if_none_match: Option<&str>,
        limit: usize,
    ) -> Result<Reply, AuthError> {
        self.check(url)?;
        let mut request = self
            .client
            .get(url.clone())
            .header(ACCEPT, JSON)
            .header(AUTHORIZATION, bearer(token)?)
            .header(HEADER_NAME, self.hail_client.clone());
        if let Some(tag) = if_none_match {
            let tag = HeaderValue::from_str(tag).map_err(|_| AuthError::Unencodable)?;
            request = request.header(IF_NONE_MATCH, tag);
        }
        self.send(request, endpoint, limit).await
    }

    pub(crate) async fn post_api(
        &self,
        url: &Url,
        endpoint: &'static str,
        token: &Secret,
        body: &'static str,
        limit: usize,
    ) -> Result<Reply, AuthError> {
        self.check(url)?;
        let request = self
            .client
            .post(url.clone())
            .header(CONTENT_TYPE, JSON)
            .header(ACCEPT, JSON)
            .header(AUTHORIZATION, bearer(token)?)
            .header(HEADER_NAME, self.hail_client.clone())
            .body(body);
        self.send(request, endpoint, limit).await
    }

    pub(crate) async fn post_form(
        &self,
        url: &Url,
        endpoint: &'static str,
        mut form: Zeroizing<String>,
    ) -> Result<Reply, AuthError> {
        self.check(url)?;
        let body = std::mem::take(&mut *form).into_bytes();
        let request = self
            .client
            .post(url.clone())
            .header(CONTENT_TYPE, FORM)
            .header(ACCEPT, JSON)
            .header(HEADER_NAME, self.hail_client.clone())
            .body(body);
        self.send(request, endpoint, MAX_RESPONSE_BYTES).await
    }

    async fn send(
        &self,
        request: RequestBuilder,
        endpoint: &'static str,
        limit: usize,
    ) -> Result<Reply, AuthError> {
        let transport = |error: reqwest::Error| AuthError::Transport {
            endpoint,
            kind: classify(&error),
        };
        let mut response = request.send().await.map_err(transport)?;
        let too_large = AuthError::ResponseTooLarge { endpoint };
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(too_large);
        }
        let headers = response.headers();
        let location = headers
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let retry_after = headers
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        let etag = headers
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let status = response.status();
        let mut body = Zeroizing::new(Vec::with_capacity(limit.min(MAX_RESPONSE_BYTES)));
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if body.len() + chunk.len() > limit {
                return Err(too_large);
            }
            if body.capacity() < body.len() + chunk.len() {
                let mut grown = Zeroizing::new(Vec::with_capacity(limit));
                grown.extend_from_slice(&body);
                body = grown;
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Reply {
            status,
            location,
            retry_after,
            etag,
            body,
        })
    }
}

impl Reply {
    pub(crate) fn json<T: DeserializeOwned>(&self, endpoint: &'static str) -> Result<T, AuthError> {
        serde_json::from_slice(&self.body).map_err(|_| AuthError::InvalidResponse { endpoint })
    }

    pub(crate) fn failure(&self, endpoint: &'static str) -> AuthError {
        let refused = self.status.is_client_error() || self.status.is_server_error();
        match serde_json::from_slice::<OAuthError>(&self.body) {
            Ok(error) if refused => AuthError::OAuth {
                endpoint,
                code: error.error,
                description: error.error_description,
                retry_after: self.retry_after,
            },
            _ => AuthError::UnexpectedStatus {
                endpoint,
                status: self.status.as_u16(),
            },
        }
    }

    pub(crate) fn oauth<T: DeserializeOwned>(
        &self,
        endpoint: &'static str,
    ) -> Result<T, AuthError> {
        if self.status == StatusCode::OK {
            self.json(endpoint)
        } else {
            Err(self.failure(endpoint))
        }
    }
}
