use std::collections::BTreeMap;
use std::net::SocketAddr;

use crate::config::OrganisationConfig;

pub const DEV_MODE_ENV: &str = "HAIL_DEV_MODE";
pub const ALLOW_REMOTE_ENV: &str = "HAIL_DEV_MODE_ALLOW_REMOTE";
pub const DEV_ORGANISATION_NAME: &str = "Development";
pub const DEV_ORGANISATION_SLUG: &str = "development";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Production,
    Development { allow_remote: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModeError {
    #[error("{name} must be 1 or 0")]
    InvalidFlag { name: &'static str },
    #[error("{ALLOW_REMOTE_ENV} is set without {DEV_MODE_ENV}=1")]
    RemoteWithoutDevMode,
    #[error(
        "development mode listens only on loopback addresses, but {key} is {addr}; use a loopback address, or set {ALLOW_REMOTE_ENV}=1 for a lab machine"
    )]
    RemoteListener { key: &'static str, addr: SocketAddr },
}

fn flag(env: &BTreeMap<String, String>, name: &'static str) -> Result<bool, ModeError> {
    match env.get(name).map(|value| value.trim()) {
        None | Some("" | "0") => Ok(false),
        Some("1") => Ok(true),
        Some(_) => Err(ModeError::InvalidFlag { name }),
    }
}

pub fn is_loopback(addr: SocketAddr) -> bool {
    addr.ip().to_canonical().is_loopback()
}

impl Mode {
    pub fn from_env(env: &BTreeMap<String, String>) -> Result<Mode, ModeError> {
        let development = flag(env, DEV_MODE_ENV)?;
        let allow_remote = flag(env, ALLOW_REMOTE_ENV)?;
        match (development, allow_remote) {
            (true, allow_remote) => Ok(Mode::Development { allow_remote }),
            (false, false) => Ok(Mode::Production),
            (false, true) => Err(ModeError::RemoteWithoutDevMode),
        }
    }

    pub fn is_development(self) -> bool {
        matches!(self, Mode::Development { .. })
    }

    pub fn check_listeners(
        self,
        listeners: &[(&'static str, Option<SocketAddr>)],
    ) -> Result<(), ModeError> {
        if self
            != (Mode::Development {
                allow_remote: false,
            })
        {
            return Ok(());
        }
        for (key, addr) in listeners {
            if let Some(addr) = addr
                && !is_loopback(*addr)
            {
                return Err(ModeError::RemoteListener { key, addr: *addr });
            }
        }
        Ok(())
    }

    pub fn organisation(self, configured: &OrganisationConfig) -> OrganisationConfig {
        match self {
            Mode::Production => configured.clone(),
            Mode::Development { .. } => OrganisationConfig {
                name: DEV_ORGANISATION_NAME.to_owned(),
                slug: DEV_ORGANISATION_SLUG.to_owned(),
            },
        }
    }

    pub fn announce(self) {
        if let Mode::Development { allow_remote } = self {
            tracing::warn!(
                allow_remote,
                "development mode is on: this server seeds a well-known administrator and must never hold real data"
            );
            if allow_remote {
                tracing::warn!(
                    "development mode accepts connections from other hosts because {ALLOW_REMOTE_ENV}=1"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn only_the_dev_mode_variable_set_to_one_turns_development_mode_on() {
        assert_eq!(Mode::from_env(&env(&[])), Ok(Mode::Production));
        assert_eq!(
            Mode::from_env(&env(&[(DEV_MODE_ENV, "0")])),
            Ok(Mode::Production)
        );
        assert_eq!(
            Mode::from_env(&env(&[(DEV_MODE_ENV, "1")])),
            Ok(Mode::Development {
                allow_remote: false
            })
        );
        assert_eq!(
            Mode::from_env(&env(&[(DEV_MODE_ENV, "1"), (ALLOW_REMOTE_ENV, "1")])),
            Ok(Mode::Development { allow_remote: true })
        );
        for value in ["true", "yes", "2"] {
            assert_eq!(
                Mode::from_env(&env(&[(DEV_MODE_ENV, value)])),
                Err(ModeError::InvalidFlag { name: DEV_MODE_ENV })
            );
        }
        assert_eq!(
            Mode::from_env(&env(&[(ALLOW_REMOTE_ENV, "1")])),
            Err(ModeError::RemoteWithoutDevMode)
        );
    }

    #[test]
    fn development_mode_refuses_non_loopback_listeners_unless_remote_is_allowed() {
        let loopback: [SocketAddr; 4] = [
            "127.0.0.1:8080".parse().unwrap(),
            "127.0.0.2:8080".parse().unwrap(),
            "[::1]:8080".parse().unwrap(),
            "[::ffff:127.0.0.1]:8080".parse().unwrap(),
        ];
        let remote: [SocketAddr; 4] = [
            "0.0.0.0:8080".parse().unwrap(),
            "[::]:8080".parse().unwrap(),
            "192.0.2.10:8080".parse().unwrap(),
            "[2001:db8::1]:8080".parse().unwrap(),
        ];
        let local = Mode::Development {
            allow_remote: false,
        };
        for addr in loopback {
            assert_eq!(
                local.check_listeners(&[("server.listen", Some(addr))]),
                Ok(())
            );
        }
        for addr in remote {
            assert_eq!(
                local.check_listeners(&[("server.listen", Some(addr))]),
                Err(ModeError::RemoteListener {
                    key: "server.listen",
                    addr
                })
            );
            assert_eq!(
                local.check_listeners(&[
                    ("server.listen", Some(loopback[0])),
                    ("server.metrics_listen", Some(addr)),
                ]),
                Err(ModeError::RemoteListener {
                    key: "server.metrics_listen",
                    addr
                })
            );
            for allowed in [Mode::Development { allow_remote: true }, Mode::Production] {
                assert_eq!(
                    allowed.check_listeners(&[
                        ("server.listen", Some(addr)),
                        ("server.metrics_listen", Some(addr)),
                    ]),
                    Ok(())
                );
            }
        }
        assert_eq!(
            local.check_listeners(&[("server.metrics_listen", None)]),
            Ok(())
        );
    }
}
