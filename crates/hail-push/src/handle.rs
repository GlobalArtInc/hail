use std::fmt;
use std::str::FromStr;

const PREFIX: &str = "apns:";
const TOKEN_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Environment {
    Sandbox,
    Production,
}

impl Environment {
    pub fn as_str(self) -> &'static str {
        match self {
            Environment::Sandbox => "sandbox",
            Environment::Production => "production",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a push handle must be apns:<sandbox|production>:<64 lowercase hexadecimal characters>")]
pub struct InvalidHandle;

#[derive(Clone, PartialEq, Eq)]
pub struct ApnsHandle {
    environment: Environment,
    token: String,
}

impl ApnsHandle {
    pub fn claims(text: &str) -> bool {
        text.starts_with(PREFIX)
    }

    pub fn environment(&self) -> Environment {
        self.environment
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }
}

impl fmt::Debug for ApnsHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApnsHandle")
            .field("environment", &self.environment)
            .field("token", &"<redacted>")
            .finish()
    }
}

impl FromStr for ApnsHandle {
    type Err = InvalidHandle;

    fn from_str(text: &str) -> Result<ApnsHandle, InvalidHandle> {
        let rest = text.strip_prefix(PREFIX).ok_or(InvalidHandle)?;
        let (environment, token) = rest.split_once(':').ok_or(InvalidHandle)?;
        let environment = match environment {
            "sandbox" => Environment::Sandbox,
            "production" => Environment::Production,
            _ => return Err(InvalidHandle),
        };
        let hex = token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if token.len() != TOKEN_CHARS || !hex {
            return Err(InvalidHandle);
        }
        Ok(ApnsHandle {
            environment,
            token: token.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_handle_names_the_environment_and_a_64_character_lowercase_hex_token() {
        let sandbox: ApnsHandle = format!("apns:sandbox:{TOKEN}").parse().unwrap();
        assert_eq!(sandbox.environment(), Environment::Sandbox);
        assert_eq!(sandbox.token(), TOKEN);
        let production: ApnsHandle = format!("apns:production:{TOKEN}").parse().unwrap();
        assert_eq!(production.environment(), Environment::Production);
        assert!(ApnsHandle::claims("apns:"));
        assert!(!ApnsHandle::claims("relay-handle"));
    }

    #[test]
    fn malformed_handles_are_refused() {
        let upper = TOKEN.to_uppercase();
        let short = &TOKEN[..63];
        let long = format!("{TOKEN}0");
        let not_hex = format!("{}g", &TOKEN[..63]);
        let refused = [
            String::new(),
            TOKEN.to_owned(),
            format!("apns:{TOKEN}"),
            format!("apns:development:{TOKEN}"),
            format!("apns:Sandbox:{TOKEN}"),
            format!("APNS:sandbox:{TOKEN}"),
            format!("apns:sandbox:{upper}"),
            format!("apns:sandbox:{short}"),
            format!("apns:sandbox:{long}"),
            format!("apns:sandbox:{not_hex}"),
            format!("apns:sandbox: {}", &TOKEN[1..]),
            format!("apns:sandbox:{TOKEN}:extra"),
            format!(" apns:sandbox:{TOKEN}"),
            format!("apns:sandbox:{TOKEN}\n"),
        ];
        for text in refused {
            assert_eq!(text.parse::<ApnsHandle>(), Err(InvalidHandle), "{text:?}");
        }
    }

    #[test]
    fn debug_output_hides_the_token() {
        let handle: ApnsHandle = format!("apns:sandbox:{TOKEN}").parse().unwrap();
        let printed = format!("{handle:?}");
        assert!(!printed.contains(TOKEN), "{printed}");
        assert!(printed.contains("Sandbox"));
    }
}
