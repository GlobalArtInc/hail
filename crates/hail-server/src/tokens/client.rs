use axum::http::HeaderMap;
use hail_proto::auth::ClientId;
use hail_proto::client::{ClientInfo, HEADER_NAME};

const MAX_APP_CHARS: usize = 64;
const MAX_VERSION_CHARS: usize = 64;
const MAX_PLATFORM_CHARS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ClientHeaderError {
    #[error("the Hail-Client header is required for this client")]
    Missing,
    #[error("the Hail-Client header is invalid")]
    Invalid,
}

fn bounded(value: &str, limit: usize) -> bool {
    !value.is_empty() && value.chars().count() <= limit
}

pub fn parse(headers: &HeaderMap) -> Result<Option<ClientInfo>, ClientHeaderError> {
    let mut values = headers.get_all(HEADER_NAME).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(ClientHeaderError::Invalid);
    }
    let text = value.to_str().map_err(|_| ClientHeaderError::Invalid)?;
    let info = ClientInfo::parse(text).map_err(|_| ClientHeaderError::Invalid)?;
    let valid = bounded(&info.app, MAX_APP_CHARS)
        && bounded(&info.version, MAX_VERSION_CHARS)
        && bounded(&info.core, MAX_VERSION_CHARS)
        && bounded(info.platform.as_str(), MAX_PLATFORM_CHARS);
    if valid {
        Ok(Some(info))
    } else {
        Err(ClientHeaderError::Invalid)
    }
}

pub fn for_client(
    client_id: &ClientId,
    headers: &HeaderMap,
) -> Result<Option<ClientInfo>, ClientHeaderError> {
    let info = parse(headers)?;
    if client_id.has_device() && info.is_none() {
        return Err(ClientHeaderError::Missing);
    }
    Ok(info)
}

pub fn label(client_id: &ClientId) -> &'static str {
    ClientId::KNOWN
        .iter()
        .find(|known| **known == client_id.as_str())
        .copied()
        .unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    const DESKTOP: &str = r#"app="hail-desktop", version="1.0.0", core="1.0.0", platform=macos"#;

    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(HEADER_NAME, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn app_clients_need_the_header_and_the_console_does_not() {
        assert_eq!(
            for_client(&ClientId::Desktop, &headers(&[])),
            Err(ClientHeaderError::Missing)
        );
        assert_eq!(for_client(&ClientId::Console, &headers(&[])), Ok(None));
        let info = for_client(&ClientId::Desktop, &headers(&[DESKTOP]))
            .unwrap()
            .unwrap();
        assert_eq!(info.version, "1.0.0");
    }

    #[test]
    fn repeated_malformed_or_oversized_headers_are_invalid() {
        assert_eq!(
            parse(&headers(&[DESKTOP, DESKTOP])),
            Err(ClientHeaderError::Invalid)
        );
        assert_eq!(
            parse(&headers(&["app=hail-desktop"])),
            Err(ClientHeaderError::Invalid)
        );
        let long = format!(
            r#"app="hail-desktop", version="{}", core="1.0.0", platform=macos"#,
            "9".repeat(MAX_VERSION_CHARS + 1)
        );
        assert_eq!(parse(&headers(&[&long])), Err(ClientHeaderError::Invalid));
    }

    #[test]
    fn labels_are_fixed_values() {
        assert_eq!(label(&ClientId::Ios), "hail-ios");
        assert_eq!(label(&ClientId::from("hail-tv")), "unknown");
    }
}
