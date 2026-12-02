#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no organisation exists")]
    NoOrganisation,
    #[error("more than one organisation exists")]
    SeveralOrganisations,
    #[error("the record was not found")]
    NotFound,
    #[error("the record conflicts with an existing one ({constraint})")]
    Conflict { constraint: String },
    #[error("the record refers to a missing record or is still referenced ({constraint})")]
    Reference { constraint: String },
    #[error("the record violates a rule of the schema ({constraint})")]
    Invalid { constraint: String },
    #[error("the record is not active")]
    Inactive,
    #[error("stored data in {0} is malformed")]
    Malformed(&'static str),
    #[error("the database rejected the statement (sqlstate {code})")]
    Rejected { code: String },
    #[error("the database is unavailable")]
    Unavailable(#[source] sqlx::Error),
    #[error("the database driver failed ({0})")]
    Driver(&'static str),
}

const UNIQUE_VIOLATION: &str = "23505";
const FOREIGN_KEY_VIOLATION: &str = "23503";
const CHECK_VIOLATION: &str = "23514";
const NOT_NULL_VIOLATION: &str = "23502";
const UNKNOWN: &str = "unknown";

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> StoreError {
        match error {
            sqlx::Error::Database(database) => {
                let code = database.code().map(|code| code.into_owned());
                let constraint = database.constraint().unwrap_or(UNKNOWN).to_owned();
                match code.as_deref() {
                    Some(UNIQUE_VIOLATION) => StoreError::Conflict { constraint },
                    Some(FOREIGN_KEY_VIOLATION) => StoreError::Reference { constraint },
                    Some(CHECK_VIOLATION) | Some(NOT_NULL_VIOLATION) => {
                        StoreError::Invalid { constraint }
                    }
                    _ => StoreError::Rejected {
                        code: code.unwrap_or_else(|| UNKNOWN.to_owned()),
                    },
                }
            }
            sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::WorkerCrashed
            | sqlx::Error::BeginFailed => StoreError::Unavailable(error),
            sqlx::Error::RowNotFound => StoreError::NotFound,
            sqlx::Error::ColumnDecode { .. } | sqlx::Error::Decode(_) => {
                StoreError::Malformed("a column")
            }
            sqlx::Error::Encode(_) => StoreError::Driver("encode"),
            sqlx::Error::Protocol(_) => StoreError::Driver("protocol"),
            _ => StoreError::Driver("other"),
        }
    }
}
