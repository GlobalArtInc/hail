use std::process::ExitCode;

use hail_core::auth::AuthError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Clean,
    Runtime,
    Usage,
    Discovery,
    Network,
}

impl Exit {
    pub fn code(self) -> u8 {
        match self {
            Exit::Clean => 0,
            Exit::Runtime => 1,
            Exit::Usage => 2,
            Exit::Discovery => 3,
            Exit::Network => 4,
        }
    }

    pub fn of_discovery(error: &AuthError) -> Exit {
        match error {
            AuthError::InvalidAddress | AuthError::InsecureUrl => Exit::Usage,
            AuthError::Transport { .. } | AuthError::Dns(_) | AuthError::NoTrustAnchors => {
                Exit::Network
            }
            AuthError::UnexpectedStatus { .. }
            | AuthError::ResponseTooLarge { .. }
            | AuthError::InvalidResponse { .. }
            | AuthError::TooManyRedirects
            | AuthError::RedirectRefused
            | AuthError::InvalidDiscovery(_) => Exit::Discovery,
            _ => Exit::Runtime,
        }
    }
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> ExitCode {
        ExitCode::from(exit.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_contract() {
        let codes = [
            Exit::Clean,
            Exit::Runtime,
            Exit::Usage,
            Exit::Discovery,
            Exit::Network,
        ]
        .map(Exit::code);
        assert_eq!(codes, [0, 1, 2, 3, 4]);
    }
}
