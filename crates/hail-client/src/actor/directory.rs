use std::time::Duration;

use hail_core::auth::Session;
use hail_core::directory::{
    DEFAULT_LIMIT, Directory, DirectoryCursor, DirectoryError, DirectoryPage, DirectoryQuery,
};
use serde_json::Value;

use super::{Actor, Reply, SessionState};
use crate::error::ErrorCode;
use crate::request::DirectorySearch;
use crate::wire::DirectorySearchWire;

fn seconds(wait: Duration) -> u64 {
    wait.as_secs() + u64::from(wait.subsec_nanos() > 0)
}

fn failure(error: &DirectoryError) -> &'static str {
    match error {
        DirectoryError::Rejected { .. } => "the server refused the search",
        DirectoryError::InvalidResponse => "the server sent an invalid page",
        DirectoryError::Auth(_) => "the session could not authorise the search",
        _ => "the search failed",
    }
}

fn outcome(searched: Result<DirectoryPage, DirectoryError>) -> Result<Value, ErrorCode> {
    let wire = match searched {
        Ok(page) => DirectorySearchWire::from(page),
        Err(DirectoryError::Superseded) => DirectorySearchWire::Superseded,
        Err(DirectoryError::RateLimited { retry_after }) => DirectorySearchWire::RateLimited {
            retry_after_secs: seconds(retry_after),
        },
        Err(DirectoryError::Unavailable { retry_after }) => DirectorySearchWire::Unavailable {
            retry_after_secs: retry_after.map(seconds),
        },
        Err(DirectoryError::Unreachable) => DirectorySearchWire::Unavailable {
            retry_after_secs: None,
        },
        Err(DirectoryError::InvalidQuery(_) | DirectoryError::InvalidCursor) => {
            return Err(ErrorCode::InvalidArgument);
        }
        Err(DirectoryError::SessionEnded) => return Err(ErrorCode::NotSignedIn),
        Err(error) => {
            tracing::warn!(reason = failure(&error), "a directory search failed");
            return Err(ErrorCode::Failed);
        }
    };
    serde_json::to_value(wire).map_err(|_| ErrorCode::Failed)
}

fn query(args: DirectorySearch) -> Result<DirectoryQuery, ErrorCode> {
    let query = DirectoryQuery::new(args.text).limit(args.limit.unwrap_or(DEFAULT_LIMIT));
    match args.cursor {
        None => Ok(query),
        Some(token) => DirectoryCursor::from_token(token)
            .map(|cursor| query.after(cursor))
            .map_err(|_| ErrorCode::InvalidArgument),
    }
}

impl Actor {
    pub(super) fn open_directory(&mut self, session: &Session) {
        self.directory = match Directory::new(session.clone()) {
            Ok(directory) => Some(directory),
            Err(error) => {
                tracing::warn!(%error, "the directory of the session cannot be searched");
                None
            }
        };
    }

    pub(super) fn directory_search(&mut self, args: DirectorySearch, reply: Reply) {
        let directory = match &self.session {
            SessionState::SignedIn { .. } => self.directory.clone(),
            SessionState::Restoring | SessionState::Unrestored | SessionState::SigningOut(_) => {
                self.directory = None;
                let waiting = DirectorySearchWire::Unavailable {
                    retry_after_secs: None,
                };
                let outcome = serde_json::to_value(waiting).map_err(|_| ErrorCode::Failed);
                return self.answer(reply, outcome);
            }
            SessionState::None | SessionState::PersonalOnly | SessionState::Revoked(_) => {
                self.directory = None;
                return self.answer(reply, Err(ErrorCode::NotSignedIn));
            }
        };
        let Some(directory) = directory else {
            return self.answer(reply, Err(ErrorCode::Unavailable));
        };
        let query = match query(args) {
            Ok(query) => query,
            Err(code) => return self.answer(reply, Err(code)),
        };
        self.spawn_now(reply, async move { outcome(directory.search(query).await) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_is_rounded_up_to_whole_seconds() {
        assert_eq!(seconds(Duration::from_secs(10)), 10);
        assert_eq!(seconds(Duration::from_millis(10_001)), 11);
        assert_eq!(seconds(Duration::from_millis(1)), 1);
    }

    #[test]
    fn search_failures_map_to_results_and_error_codes() {
        let value = |error| outcome(Err(error));
        assert_eq!(
            value(DirectoryError::Superseded),
            Ok(serde_json::json!({ "status": "superseded" }))
        );
        assert_eq!(
            value(DirectoryError::RateLimited {
                retry_after: Duration::from_millis(2500)
            }),
            Ok(serde_json::json!({ "status": "rate_limited", "retryAfterSecs": 3 }))
        );
        assert_eq!(
            value(DirectoryError::Unavailable {
                retry_after: Some(Duration::from_secs(30))
            }),
            Ok(serde_json::json!({ "status": "unavailable", "retryAfterSecs": 30 }))
        );
        assert_eq!(
            value(DirectoryError::Unreachable),
            Ok(serde_json::json!({ "status": "unavailable", "retryAfterSecs": null }))
        );
        assert_eq!(
            value(DirectoryError::InvalidQuery("too long")),
            Err(ErrorCode::InvalidArgument)
        );
        assert_eq!(
            value(DirectoryError::SessionEnded),
            Err(ErrorCode::NotSignedIn)
        );
        assert_eq!(
            value(DirectoryError::Rejected { status: 403 }),
            Err(ErrorCode::Failed)
        );
    }
}
