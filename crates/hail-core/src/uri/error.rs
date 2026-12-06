use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum UriError {
    #[error("the link is empty")]
    Empty,
    #[error("the link is too long")]
    TooLong,
    #[error("the link contains a character that is not allowed")]
    IllegalCharacter,
    #[error("the link scheme is not supported")]
    UnsupportedScheme,
    #[error("the link contains a malformed percent escape")]
    MalformedEscape,
    #[error("the phone number is not valid")]
    InvalidNumber,
    #[error("the SIP user part is not valid")]
    InvalidUser,
    #[error("the link carries a password")]
    PasswordNotAllowed,
    #[error("the host is not valid")]
    InvalidHost,
    #[error("the port is not valid")]
    InvalidPort,
    #[error("the link carries SIP headers")]
    HeadersNotAllowed,
    #[error("the link carries an unsupported parameter")]
    UnsupportedParameter,
    #[error("the link carries an invalid parameter")]
    InvalidParameter,
}
