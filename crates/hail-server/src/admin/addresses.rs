use hail_proto::discovery::Issuer;

use super::SIGN_IN_PATH;
use crate::oauth::authorize::console_redirect_uri;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addresses {
    pub origin: String,
    pub callback_url: String,
    pub sign_in_url: String,
    pub server_address: String,
}

impl Addresses {
    pub fn of(issuer: &Issuer) -> Addresses {
        let url = issuer.url();
        let origin = url.origin().ascii_serialization();
        let host = url.host_str().unwrap_or_default();
        let server_address = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        Addresses {
            callback_url: console_redirect_uri(issuer.as_str()),
            sign_in_url: format!("{origin}{SIGN_IN_PATH}"),
            origin,
            server_address,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(issuer: &str) -> Addresses {
        Addresses::of(&issuer.parse().unwrap())
    }

    #[test]
    fn the_callback_is_the_one_registered_for_the_console_under_the_issuer() {
        assert_eq!(
            addresses("https://hail.example.com/"),
            Addresses {
                origin: "https://hail.example.com".to_owned(),
                callback_url: "https://hail.example.com/console/callback".to_owned(),
                sign_in_url: "https://hail.example.com/console/sign-in".to_owned(),
                server_address: "hail.example.com".to_owned(),
            }
        );
        assert_eq!(
            addresses("https://hail.example.com:8443/hail/"),
            Addresses {
                origin: "https://hail.example.com:8443".to_owned(),
                callback_url: "https://hail.example.com:8443/hail/console/callback".to_owned(),
                sign_in_url: "https://hail.example.com:8443/console/sign-in".to_owned(),
                server_address: "hail.example.com:8443".to_owned(),
            }
        );
    }
}
