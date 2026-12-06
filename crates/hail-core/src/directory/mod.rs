mod limiter;
mod query;
mod wire;

use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hail_proto::Secret;
use hail_proto::problem::Problem;
use reqwest::StatusCode;
use thiserror::Error;
use tokio::sync::watch;
use url::Url;

use crate::auth::http::Reply;
use crate::auth::{AuthError, Clock, Session};
use crate::directory::limiter::Limiter;
use crate::directory::query::Checked;
use crate::directory::wire::WirePage;

pub use crate::directory::limiter::{DEFAULT_RETRY_AFTER, MAX_PER_WINDOW, MAX_RETRY_AFTER, WINDOW};
pub use crate::directory::query::{
    DEFAULT_LIMIT, DirectoryCursor, DirectoryEntry, DirectoryPage, DirectoryQuery,
    MAX_CURSOR_CHARS, MAX_LIMIT, MAX_QUERY_CHARS,
};

const PATH: &str = "/api/v1/directory";
const ENDPOINT: &str = "directory";
const MAX_BODY_BYTES: usize = 256 * 1024;
const INVALID_CURSOR: &str = "invalid_cursor";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DirectoryError {
    #[error("invalid directory query: {0}")]
    InvalidQuery(&'static str),
    #[error("the directory cursor is not valid")]
    InvalidCursor,
    #[error("a newer directory search replaced this one")]
    Superseded,
    #[error("too many directory searches, retry in {retry_after:?}")]
    RateLimited { retry_after: Duration },
    #[error("the directory server cannot be reached")]
    Unreachable,
    #[error("the directory is unavailable")]
    Unavailable { retry_after: Option<Duration> },
    #[error("the session has ended")]
    SessionEnded,
    #[error("the directory request was refused with HTTP status {status}")]
    Rejected { status: u16 },
    #[error("the directory response is not valid")]
    InvalidResponse,
    #[error(transparent)]
    Auth(AuthError),
}

fn session_failure(error: AuthError) -> DirectoryError {
    match error {
        AuthError::SessionEnded | AuthError::SignedOut => DirectoryError::SessionEnded,
        AuthError::Transport { .. } => DirectoryError::Unreachable,
        other => DirectoryError::Auth(other),
    }
}

struct Inner {
    session: Session,
    url: Url,
    clock: Arc<dyn Clock>,
    generation: watch::Sender<u64>,
    gate: tokio::sync::Mutex<()>,
    limiter: Mutex<Limiter>,
}

#[derive(Clone)]
pub struct Directory {
    inner: Arc<Inner>,
}

impl fmt::Debug for Directory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Directory")
            .field("issuer", self.inner.session.issuer())
            .finish_non_exhaustive()
    }
}

impl Directory {
    pub fn new(session: Session) -> Result<Directory, DirectoryError> {
        let url = session.issuer().url().join(PATH).map_err(|_| {
            DirectoryError::Auth(AuthError::InvalidDiscovery(
                "the issuer cannot carry API paths".into(),
            ))
        })?;
        let clock = Arc::clone(session.client().clock());
        Ok(Directory {
            inner: Arc::new(Inner {
                session,
                url,
                clock,
                generation: watch::Sender::new(0),
                gate: tokio::sync::Mutex::new(()),
                limiter: Mutex::new(Limiter::default()),
            }),
        })
    }

    pub async fn search(&self, query: DirectoryQuery) -> Result<DirectoryPage, DirectoryError> {
        let checked = query.checked()?;
        let mut mine = 0;
        self.inner.generation.send_modify(|generation| {
            *generation = generation.wrapping_add(1);
            mine = *generation;
        });
        let mut watcher = self.inner.generation.subscribe();
        let run = async {
            let _single_flight = self.inner.gate.lock().await;
            self.inner.fetch(&checked).await
        };
        tokio::select! {
            biased;
            () = replaced(&mut watcher, mine) => Err(DirectoryError::Superseded),
            outcome = run => outcome,
        }
    }
}

async fn replaced(watcher: &mut watch::Receiver<u64>, mine: u64) {
    let _ = watcher.wait_for(|generation| *generation != mine).await;
}

fn classify(status: StatusCode, body: &[u8]) -> DirectoryError {
    let code = serde_json::from_slice::<Problem>(body)
        .ok()
        .and_then(|problem| problem.code);
    if status == StatusCode::BAD_REQUEST && code.as_deref() == Some(INVALID_CURSOR) {
        DirectoryError::InvalidCursor
    } else {
        DirectoryError::Rejected {
            status: status.as_u16(),
        }
    }
}

impl Inner {
    fn admit(&self) -> Result<(), DirectoryError> {
        let now = self.clock.now();
        self.limiter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .admit(now)
            .map_err(|retry_after| DirectoryError::RateLimited { retry_after })
    }

    fn block(&self, asked: Option<Duration>) -> Duration {
        let now = self.clock.now();
        self.limiter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block(now, asked)
    }

    fn url_for(&self, checked: &Checked) -> Url {
        let mut url = self.url.clone();
        {
            let mut pairs = url.query_pairs_mut();
            if !checked.text.is_empty() {
                pairs.append_pair("q", &checked.text);
            }
            pairs.append_pair("limit", &checked.limit.to_string());
            if let Some(cursor) = &checked.cursor {
                pairs.append_pair("cursor", cursor.token());
            }
        }
        url
    }

    async fn fetch(&self, checked: &Checked) -> Result<DirectoryPage, DirectoryError> {
        self.admit()?;
        let url = self.url_for(checked);
        let http = self.session.client().http();
        let url = &url;
        let reply = self
            .authorized(|token| async move {
                http.get_api(url, ENDPOINT, &token, None, MAX_BODY_BYTES)
                    .await
            })
            .await?;
        match reply.status {
            StatusCode::OK => self.page(&reply, checked.limit),
            StatusCode::TOO_MANY_REQUESTS => Err(DirectoryError::RateLimited {
                retry_after: self.block(reply.retry_after),
            }),
            status if status.is_server_error() => {
                if reply.retry_after.is_some() {
                    self.block(reply.retry_after);
                }
                Err(DirectoryError::Unavailable {
                    retry_after: reply.retry_after,
                })
            }
            status => Err(classify(status, &reply.body)),
        }
    }

    fn page(&self, reply: &Reply, limit: u32) -> Result<DirectoryPage, DirectoryError> {
        let page: WirePage =
            serde_json::from_slice(&reply.body).map_err(|_| DirectoryError::InvalidResponse)?;
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        if page.entries.len() > limit
            || page
                .entries
                .iter()
                .any(|entry| entry.id.is_empty() || entry.name.is_empty())
        {
            return Err(DirectoryError::InvalidResponse);
        }
        let next = match page.next_cursor {
            Some(token) if !token.is_empty() => Some(
                DirectoryCursor::from_token(token).map_err(|_| DirectoryError::InvalidResponse)?,
            ),
            _ => None,
        };
        let source = self.session.issuer().as_str();
        tracing::debug!(
            entries = page.entries.len(),
            more = next.is_some(),
            "directory page"
        );
        Ok(DirectoryPage {
            entries: page
                .entries
                .into_iter()
                .map(|entry| DirectoryEntry {
                    id: entry.id,
                    name: entry.name,
                    extensions: entry.extensions,
                    email: entry.email,
                    department: entry.department,
                    source: source.to_owned(),
                })
                .collect(),
            next,
        })
    }

    async fn authorized<'a, F, Fut>(&'a self, send: F) -> Result<Reply, DirectoryError>
    where
        F: Fn(Secret) -> Fut,
        Fut: Future<Output = Result<Reply, AuthError>> + 'a,
    {
        let unavailable = DirectoryError::Unavailable { retry_after: None };
        let token = self.session.access_token().await.map_err(session_failure)?;
        let reply = send(token.clone()).await.map_err(request_failure)?;
        if reply.status != StatusCode::UNAUTHORIZED {
            return Ok(reply);
        }
        let token = self
            .session
            .refresh_after_rejection(&token)
            .await
            .map_err(session_failure)?;
        let reply = send(token).await.map_err(request_failure)?;
        if reply.status == StatusCode::UNAUTHORIZED {
            return Err(unavailable);
        }
        Ok(reply)
    }
}

fn request_failure(error: AuthError) -> DirectoryError {
    match error {
        AuthError::Transport { .. } => DirectoryError::Unreachable,
        AuthError::ResponseTooLarge { .. } => DirectoryError::InvalidResponse,
        other => DirectoryError::Auth(other),
    }
}
