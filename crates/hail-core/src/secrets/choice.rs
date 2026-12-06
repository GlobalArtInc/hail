use std::env;
use std::ffi::OsString;
use std::str::FromStr;

use thiserror::Error;

pub const SECRET_STORE_ENV: &str = "HAIL_SECRET_STORE";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SecretStoreChoice {
    #[default]
    Auto,
    LoginKeychain,
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown secret store {0:?}: expected auto, login-keychain or memory")]
pub struct UnknownSecretStore(String);

impl SecretStoreChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::LoginKeychain => "login-keychain",
            Self::Memory => "memory",
        }
    }

    pub fn from_env() -> Result<SecretStoreChoice, UnknownSecretStore> {
        from_value(env::var_os(SECRET_STORE_ENV), true)
    }

    pub fn from_env_in_debug_builds() -> Result<SecretStoreChoice, UnknownSecretStore> {
        from_value(env::var_os(SECRET_STORE_ENV), app_build_reads_env())
    }
}

impl FromStr for SecretStoreChoice {
    type Err = UnknownSecretStore;

    fn from_str(text: &str) -> Result<SecretStoreChoice, UnknownSecretStore> {
        [Self::Auto, Self::LoginKeychain, Self::Memory]
            .into_iter()
            .find(|choice| choice.as_str() == text)
            .ok_or_else(|| UnknownSecretStore(text.to_owned()))
    }
}

fn app_build_reads_env() -> bool {
    cfg!(debug_assertions)
}

fn from_value(
    value: Option<OsString>,
    honoured: bool,
) -> Result<SecretStoreChoice, UnknownSecretStore> {
    match value {
        Some(value) if honoured => match value.into_string() {
            Ok(text) => text.parse(),
            Err(raw) => Err(UnknownSecretStore(raw.to_string_lossy().into_owned())),
        },
        _ => Ok(SecretStoreChoice::Auto),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Option<OsString> {
        Some(OsString::from(text))
    }

    #[test]
    fn names_round_trip_and_nothing_else_parses() {
        for choice in [
            SecretStoreChoice::Auto,
            SecretStoreChoice::LoginKeychain,
            SecretStoreChoice::Memory,
        ] {
            assert_eq!(choice.as_str().parse(), Ok(choice));
        }
        for text in ["", "Auto", "login_keychain", "keychain", "file", " memory"] {
            assert_eq!(
                text.parse::<SecretStoreChoice>(),
                Err(UnknownSecretStore(text.to_owned()))
            );
        }
    }

    #[test]
    fn an_unset_variable_means_auto() {
        assert_eq!(from_value(None, true), Ok(SecretStoreChoice::Auto));
        assert_eq!(from_value(None, false), Ok(SecretStoreChoice::Auto));
    }

    #[test]
    fn a_build_that_does_not_read_the_variable_stays_on_auto() {
        for text in ["login-keychain", "memory", "bogus"] {
            assert_eq!(from_value(value(text), false), Ok(SecretStoreChoice::Auto));
        }
    }

    #[test]
    fn a_build_that_reads_the_variable_follows_it() {
        assert_eq!(
            from_value(value("login-keychain"), true),
            Ok(SecretStoreChoice::LoginKeychain)
        );
        assert_eq!(
            from_value(value("bogus"), true),
            Err(UnknownSecretStore("bogus".to_owned()))
        );
    }

    #[test]
    fn only_a_debug_app_build_reads_the_variable() {
        assert_eq!(app_build_reads_env(), cfg!(debug_assertions));
    }
}
