use url::{Host, Url};

use crate::auth::error::AuthError;

const MAX_INPUT_CHARS: usize = 2048;
const HOST_FORBIDDEN: [char; 5] = ['/', '?', '#', '@', '\\'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerAddress {
    Origin(Url),
    Email { domain: String },
}

impl ServerAddress {
    pub fn parse(input: &str) -> Result<ServerAddress, AuthError> {
        let text = input.trim();
        if text.is_empty()
            || text.chars().count() > MAX_INPUT_CHARS
            || text.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(AuthError::InvalidAddress);
        }
        if text.contains("://") {
            return origin_of_url(text).map(ServerAddress::Origin);
        }
        if let Some((local, domain)) = text.rsplit_once('@') {
            if local.is_empty() || domain.contains(':') {
                return Err(AuthError::InvalidAddress);
            }
            let origin = origin_of_host(domain)?;
            if !matches!(origin.host(), Some(Host::Domain(_))) {
                return Err(AuthError::InvalidAddress);
            }
            let domain = origin
                .host_str()
                .ok_or(AuthError::InvalidAddress)?
                .to_owned();
            return Ok(ServerAddress::Email { domain });
        }
        origin_of_host(text).map(ServerAddress::Origin)
    }
}

fn has_empty_label(url: &Url) -> bool {
    matches!(url.host(), Some(Host::Domain(name)) if name.split('.').any(str::is_empty))
}

fn origin_of_url(text: &str) -> Result<Url, AuthError> {
    let url = Url::parse(text).map_err(|_| AuthError::InvalidAddress)?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
        || has_empty_label(&url)
        || url.port() == Some(0)
    {
        return Err(AuthError::InvalidAddress);
    }
    Url::parse(&url.origin().ascii_serialization()).map_err(|_| AuthError::InvalidAddress)
}

fn origin_of_host(text: &str) -> Result<Url, AuthError> {
    if text.is_empty() || text.contains(HOST_FORBIDDEN) {
        return Err(AuthError::InvalidAddress);
    }
    let url = Url::parse(&format!("https://{text}/")).map_err(|_| AuthError::InvalidAddress)?;
    if url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || has_empty_label(&url)
        || url.port() == Some(0)
    {
        return Err(AuthError::InvalidAddress);
    }
    Ok(url)
}
