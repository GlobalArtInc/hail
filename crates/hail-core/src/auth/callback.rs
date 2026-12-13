use std::collections::BTreeSet;

use hail_proto::Secret;
use hail_proto::auth::OAuthErrorCode;
use subtle::ConstantTimeEq;
use url::{Url, form_urlencoded};
use zeroize::Zeroizing;

use crate::auth::error::{AuthError, CallbackError};

pub const MAX_CALLBACK_BYTES: usize = 8 * 1024;
const SPECIAL_SCHEMES: [&str; 6] = ["http", "https", "ws", "wss", "ftp", "file"];

pub(crate) struct Expected<'a> {
    pub(crate) state: &'a Secret,
    pub(crate) issuer: &'a str,
}

pub(crate) enum Callback {
    Code(Secret),
    Refused {
        code: OAuthErrorCode,
        description: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppRedirect {
    uri: String,
}

impl AppRedirect {
    pub(crate) fn parse(uri: &str) -> Result<AppRedirect, AuthError> {
        let refused = AuthError::InvalidConfig(
            "the app redirect must be a scheme and an absolute path without host, query or fragment",
        );
        let url = Url::parse(uri).map_err(|_| refused.clone())?;
        let after_scheme = uri.get(url.scheme().len() + 1..).unwrap_or_default();
        let usable = url.as_str() == uri
            && !SPECIAL_SCHEMES.contains(&url.scheme())
            && url.scheme().contains('.')
            && after_scheme.starts_with('/')
            && !after_scheme.starts_with("//")
            && !url.path().contains("//")
            && !url.path().ends_with('/')
            && !url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path().len() > 1
            && url.path().starts_with('/')
            && !url.path().starts_with("//");
        if !usable {
            return Err(refused);
        }
        Ok(AppRedirect {
            uri: uri.to_owned(),
        })
    }

    pub(crate) fn uri(&self) -> &str {
        &self.uri
    }

    pub(crate) fn evaluate(
        &self,
        received: &str,
        expected: &Expected<'_>,
    ) -> Result<Callback, CallbackError> {
        if received.len() > MAX_CALLBACK_BYTES || !received.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(CallbackError::Malformed);
        }
        let (target, query) = received.split_once('?').ok_or(CallbackError::Malformed)?;
        if target.as_bytes() != self.uri.as_bytes() || query.contains('#') {
            return Err(CallbackError::Malformed);
        }
        evaluate_query(query, expected)
    }
}

pub(crate) fn evaluate_query(
    query: &str,
    expected: &Expected<'_>,
) -> Result<Callback, CallbackError> {
    let mut seen = BTreeSet::new();
    let mut state = None;
    let mut issuer = None;
    let mut code = None;
    let mut error = None;
    let mut description = None;
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        if !seen.insert(name.clone().into_owned()) {
            return Err(CallbackError::Malformed);
        }
        match name.as_ref() {
            "state" => state = Some(Zeroizing::new(value.into_owned())),
            "iss" => issuer = Some(value.into_owned()),
            "code" => code = Some(Secret::new(value.into_owned())),
            "error" => error = Some(value.into_owned()),
            "error_description" => description = Some(value.into_owned()),
            _ => {}
        }
    }
    let state = state.ok_or(CallbackError::Malformed)?;
    let matches: bool = state
        .as_bytes()
        .ct_eq(expected.state.expose().as_bytes())
        .into();
    if !matches {
        return Err(CallbackError::StateMismatch);
    }
    if issuer.as_deref() != Some(expected.issuer) {
        return Err(CallbackError::IssuerMismatch);
    }
    match (code, error) {
        (Some(code), None) if !code.expose().is_empty() => Ok(Callback::Code(code)),
        (None, Some(error)) if !error.is_empty() => Ok(Callback::Refused {
            code: OAuthErrorCode::from(error),
            description,
        }),
        _ => Err(CallbackError::Malformed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URI: &str = "dev.globalart.hail:/oauth/callback";
    const ISSUER: &str = "https://hail.example";
    const STATE: &str = "state-4b1d9e";

    fn evaluate(received: &str) -> Result<Callback, CallbackError> {
        let state = Secret::new(STATE);
        let expected = Expected {
            state: &state,
            issuer: ISSUER,
        };
        AppRedirect::parse(URI)
            .unwrap()
            .evaluate(received, &expected)
    }

    fn outcome(received: &str) -> Result<String, CallbackError> {
        evaluate(received).map(|callback| match callback {
            Callback::Code(code) => format!("code {}", code.expose()),
            Callback::Refused { code, .. } => format!("refused {code}"),
        })
    }

    const QUERY: &str = "code=c-77&state=state-4b1d9e&iss=https%3A%2F%2Fhail.example";

    #[test]
    fn the_registered_uri_with_state_and_issuer_returns_the_code() {
        assert_eq!(
            outcome(&format!("{URI}?{QUERY}")),
            Ok("code c-77".to_owned())
        );
        assert_eq!(AppRedirect::parse(URI).unwrap().uri(), URI);
    }

    #[test]
    fn a_foreign_scheme_is_refused() {
        assert_eq!(
            outcome(&format!("dev.evil.hail:/oauth/callback?{QUERY}")).err(),
            Some(CallbackError::Malformed)
        );
        assert_eq!(
            outcome(&format!("DEV.GLOBALART.HAIL:/oauth/callback?{QUERY}")).err(),
            Some(CallbackError::Malformed)
        );
    }

    #[test]
    fn a_foreign_path_is_refused() {
        assert_eq!(
            outcome(&format!("dev.globalart.hail:/oauth/other?{QUERY}")).err(),
            Some(CallbackError::Malformed)
        );
    }

    #[test]
    fn a_host_is_refused() {
        assert_eq!(
            outcome(&format!(
                "dev.globalart.hail://evil.example/oauth/callback?{QUERY}"
            ))
            .err(),
            Some(CallbackError::Malformed)
        );
    }

    #[test]
    fn an_extra_path_segment_is_refused() {
        assert_eq!(
            outcome(&format!("{URI}/more?{QUERY}")).err(),
            Some(CallbackError::Malformed)
        );
    }

    #[test]
    fn a_fragment_or_a_missing_query_is_refused() {
        assert_eq!(
            outcome(&format!("{URI}?{QUERY}#x")).err(),
            Some(CallbackError::Malformed)
        );
        assert_eq!(outcome(URI).err(), Some(CallbackError::Malformed));
    }

    #[test]
    fn another_state_is_refused() {
        assert_eq!(
            outcome(&format!(
                "{URI}?code=c-77&state=state-4b1d9f&iss=https%3A%2F%2Fhail.example"
            ))
            .err(),
            Some(CallbackError::StateMismatch)
        );
    }

    #[test]
    fn another_issuer_is_refused() {
        assert_eq!(
            outcome(&format!(
                "{URI}?code=c-77&state=state-4b1d9e&iss=https%3A%2F%2Fevil.example"
            ))
            .err(),
            Some(CallbackError::IssuerMismatch)
        );
    }

    #[test]
    fn an_access_denied_error_is_returned_as_an_oauth_refusal() {
        assert_eq!(
            outcome(&format!(
                "{URI}?error=access_denied&state=state-4b1d9e&iss=https%3A%2F%2Fhail.example"
            )),
            Ok("refused access_denied".to_owned())
        );
    }

    #[test]
    fn an_app_redirect_with_a_host_or_a_web_scheme_is_not_configurable() {
        for uri in [
            "dev.globalart.hail://host/oauth/callback",
            "https://hail.example/oauth/callback",
            "dev.globalart.hail:/oauth/callback?x=1",
            "dev.globalart.hail:oauth/callback",
            "dev.globalart.hail:/",
            "dev.globalart.hail:///oauth/callback",
            "dev.globalart.hail:/oauth/callback/",
            "dev.globalart.hail:/oauth//callback",
            "hail:/oauth/callback",
            "javascript:/oauth/callback",
            "not a uri",
        ] {
            assert!(AppRedirect::parse(uri).is_err(), "{uri}");
        }
    }
}
