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
        from_value(env::var_os(SECRET_STORE_ENV), true, Self::Auto)
    }

    pub fn from_env_in_debug_builds() -> Result<SecretStoreChoice, UnknownSecretStore> {
        from_value(
            env::var_os(SECRET_STORE_ENV),
            cfg!(debug_assertions),
            Self::Auto,
        )
    }

    pub fn from_env_preferring_login_keychain() -> Result<SecretStoreChoice, UnknownSecretStore> {
        from_value(env::var_os(SECRET_STORE_ENV), true, Self::LoginKeychain)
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

fn from_value(
    value: Option<OsString>,
    honoured: bool,
    unset: SecretStoreChoice,
) -> Result<SecretStoreChoice, UnknownSecretStore> {
    match value {
        Some(value) if honoured => match value.into_string() {
            Ok(text) => text.parse(),
            Err(raw) => Err(UnknownSecretStore(raw.to_string_lossy().into_owned())),
        },
        _ => Ok(unset),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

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
    fn an_unset_variable_means_the_default_of_the_caller() {
        for unset in [SecretStoreChoice::Auto, SecretStoreChoice::LoginKeychain] {
            assert_eq!(from_value(None, true, unset), Ok(unset));
            assert_eq!(from_value(None, false, unset), Ok(unset));
        }
    }

    #[test]
    fn a_build_that_does_not_read_the_variable_stays_on_its_default() {
        for text in ["login-keychain", "memory", "bogus"] {
            assert_eq!(
                from_value(value(text), false, SecretStoreChoice::Auto),
                Ok(SecretStoreChoice::Auto)
            );
        }
    }

    #[test]
    fn a_build_that_reads_the_variable_follows_it_whatever_its_default() {
        for unset in [SecretStoreChoice::Auto, SecretStoreChoice::LoginKeychain] {
            for choice in [
                SecretStoreChoice::Auto,
                SecretStoreChoice::LoginKeychain,
                SecretStoreChoice::Memory,
            ] {
                assert_eq!(from_value(value(choice.as_str()), true, unset), Ok(choice));
            }
            assert_eq!(
                from_value(value("bogus"), true, unset),
                Err(UnknownSecretStore("bogus".to_owned()))
            );
        }
    }

    const CHILD_ENV: &str = "HAIL_TEST_SECRET_STORE_CHILD";

    #[cfg(debug_assertions)]
    const APP_BUILD_CHOICE: SecretStoreChoice = SecretStoreChoice::Memory;

    #[cfg(not(debug_assertions))]
    const APP_BUILD_CHOICE: SecretStoreChoice = SecretStoreChoice::Auto;

    #[test]
    fn only_a_debug_app_build_reads_the_variable() {
        if env::var_os(CHILD_ENV).is_some() {
            assert_eq!(
                SecretStoreChoice::from_env_in_debug_builds(),
                Ok(APP_BUILD_CHOICE)
            );
            assert_eq!(SecretStoreChoice::from_env(), Ok(SecretStoreChoice::Memory));
            assert_eq!(
                SecretStoreChoice::from_env_preferring_login_keychain(),
                Ok(SecretStoreChoice::Memory)
            );
            return;
        }
        let module = module_path!().split_once("::").unwrap().1;
        let name = format!("{module}::only_a_debug_app_build_reads_the_variable");
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", name.as_str(), "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .env(SECRET_STORE_ENV, "memory")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        assert!(stdout.contains("1 passed"), "{stdout}");
    }
}
