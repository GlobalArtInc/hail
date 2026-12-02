use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    InvalidFieldName(String),
    ReservedFieldName(String),
    DuplicateFieldName(String),
    ChoiceWithoutOptions(String),
    OptionsOnNonChoice(String),
    EdgeModeMismatch,
    EdgeNotRequired,
    ExpiresAtMismatch,
    MissingParameter(&'static str),
    InvalidCodeChallenge,
    UnknownValue(&'static str),
    InvalidIssuer,
    UntrustedSource,
    CrossOriginEndpoint(&'static str),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFieldName(name) => write!(f, "invalid field name `{name}`"),
            Self::ReservedFieldName(name) => write!(f, "reserved field name `{name}`"),
            Self::DuplicateFieldName(name) => write!(f, "duplicate field name `{name}`"),
            Self::ChoiceWithoutOptions(name) => {
                write!(f, "choice field `{name}` needs a non-empty options list")
            }
            Self::OptionsOnNonChoice(name) => {
                write!(
                    f,
                    "field `{name}` is not a choice and must not have options"
                )
            }
            Self::EdgeModeMismatch => {
                f.write_str("credential_mode is edge exactly when edge is present")
            }
            Self::EdgeNotRequired => f.write_str("an account with edge must list edge in requires"),
            Self::ExpiresAtMismatch => {
                f.write_str("expires_at is required for ephemeral credentials and absent otherwise")
            }
            Self::MissingParameter(name) => write!(f, "missing parameter `{name}`"),
            Self::InvalidCodeChallenge => {
                f.write_str("code_challenge must be 43 to 128 unreserved characters")
            }
            Self::UnknownValue(field) => write!(f, "field `{field}` has an unknown value"),
            Self::InvalidIssuer => f.write_str("issuer is not a valid issuer URL"),
            Self::UntrustedSource => {
                f.write_str("the discovery document was not served from the issuer origin")
            }
            Self::CrossOriginEndpoint(name) => {
                write!(f, "endpoint `{name}` is not same-origin with the issuer")
            }
        }
    }
}

impl std::error::Error for ValidationError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormError {
    Encode(String),
    Decode(String),
    DuplicateParameter,
    InvalidEncoding,
    Invalid(ValidationError),
}

impl fmt::Display for FormError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encode(message) => write!(f, "cannot encode form: {message}"),
            Self::Decode(message) => write!(f, "cannot decode form: {message}"),
            Self::DuplicateParameter => f.write_str("cannot decode form: a parameter is repeated"),
            Self::InvalidEncoding => f.write_str("cannot decode form: a value is not UTF-8"),
            Self::Invalid(error) => write!(f, "invalid form: {error}"),
        }
    }
}

impl std::error::Error for FormError {}

impl From<ValidationError> for FormError {
    fn from(error: ValidationError) -> Self {
        Self::Invalid(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentError {
    Json(String),
    Invalid(ValidationError),
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(message) => write!(f, "cannot parse document: {message}"),
            Self::Invalid(error) => write!(f, "invalid document: {error}"),
        }
    }
}

impl std::error::Error for DocumentError {}

impl From<ValidationError> for DocumentError {
    fn from(error: ValidationError) -> Self {
        Self::Invalid(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidValue(pub &'static str);

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}", self.0)
    }
}

impl std::error::Error for InvalidValue {}
