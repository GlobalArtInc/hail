use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hail_core::PlainSettings;
use hail_core::history::{HistoryCursor, HistoryError, HistoryId, HistoryQuery, MAX_PAGE_ENTRIES};
use serde_json::Value;
use tokio::sync::Mutex;

use super::{Actor, Reply, Work};
use crate::error::ErrorCode;
use crate::request::{AccountRef, HistoryPage};
use crate::wire::{HistoryPageWire, HistoryWire};

pub const HISTORY_SEEN_SETTING: &str = "history.seen_until_ms";
pub(crate) const PAGE_SIZE: usize = MAX_PAGE_ENTRIES;
const MAX_ID_DIGITS: usize = 19;

#[derive(Default)]
pub(crate) struct HistoryMarks {
    rev: AtomicU64,
    seen_until_ms: AtomicU64,
    marking: Mutex<()>,
}

impl HistoryMarks {
    pub(crate) fn changed(&self) {
        self.rev.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn wire(&self) -> HistoryWire {
        HistoryWire {
            rev: self.rev.load(Ordering::SeqCst),
            seen_until_ms: self.seen_until_ms.load(Ordering::SeqCst),
        }
    }

    pub(crate) async fn load(&self, settings: &PlainSettings) {
        match settings.get_int(HISTORY_SEEN_SETTING).await {
            Ok(Some(stored)) => match u64::try_from(stored) {
                Ok(seen) => self.seen_until_ms.store(seen, Ordering::SeqCst),
                Err(_) => tracing::warn!("the stored history seen mark is negative; it is ignored"),
            },
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "the history seen mark could not be read"),
        }
    }

    async fn mark_seen(&self, settings: &PlainSettings) -> Result<Value, ErrorCode> {
        let _marking = self.marking.lock().await;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            .ok_or(ErrorCode::Failed)?;
        let seen = now.max(self.seen_until_ms.load(Ordering::SeqCst));
        let stored = i64::try_from(seen).map_err(|_| ErrorCode::Failed)?;
        settings
            .set(HISTORY_SEEN_SETTING, stored)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "the history seen mark could not be stored");
                ErrorCode::Failed
            })?;
        self.seen_until_ms.store(seen, Ordering::SeqCst);
        Ok(Value::Null)
    }
}

fn history_error(error: HistoryError) -> ErrorCode {
    match error {
        HistoryError::InvalidSearch | HistoryError::InvalidPageSize => ErrorCode::InvalidArgument,
        error => {
            tracing::warn!(%error, "the history request failed");
            ErrorCode::Failed
        }
    }
}

fn page_query(args: HistoryPage) -> Result<HistoryQuery, ErrorCode> {
    let after = args
        .cursor
        .map(|cursor| cursor.parse::<HistoryCursor>())
        .transpose()
        .map_err(|_| ErrorCode::InvalidArgument)?;
    Ok(HistoryQuery {
        search: args.search,
        limit: PAGE_SIZE,
        after,
    })
}

fn history_id(text: &str) -> Result<HistoryId, ErrorCode> {
    if text.is_empty()
        || text.len() > MAX_ID_DIGITS
        || !text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ErrorCode::InvalidArgument);
    }
    text.parse::<i64>()
        .map(HistoryId::new)
        .map_err(|_| ErrorCode::InvalidArgument)
}

impl Actor {
    pub(super) fn spawn_now(
        &mut self,
        reply: Reply,
        work: impl Future<Output = Result<Value, ErrorCode>> + Send + 'static,
    ) {
        let handle = self.work.spawn(async move { Work::Answer(work.await) });
        self.pending.insert(handle.id(), reply);
    }

    pub(super) fn history_page(&mut self, args: HistoryPage, reply: Reply) {
        let query = match page_query(args) {
            Ok(query) => query,
            Err(code) => return self.answer(reply, Err(code)),
        };
        let history = self.core.history();
        self.spawn_now(reply, async move {
            let page = history.page(query).await.map_err(history_error)?;
            let page = HistoryPageWire::from_core(page).map_err(|_| {
                tracing::error!("the history holds a kind this client cannot send");
                ErrorCode::Failed
            })?;
            serde_json::to_value(page).map_err(|_| ErrorCode::Failed)
        });
    }

    pub(super) fn history_delete(&mut self, args: AccountRef, reply: Reply) {
        let id = match history_id(&args.id) {
            Ok(id) => id,
            Err(code) => return self.answer(reply, Err(code)),
        };
        let history = self.core.history();
        let marks = Arc::clone(&self.history_marks);
        self.spawn_now(reply, async move {
            if history.delete(id).await.map_err(history_error)? {
                marks.changed();
                Ok(Value::Null)
            } else {
                Err(ErrorCode::NotFound)
            }
        });
    }

    pub(super) fn history_clear(&mut self, reply: Reply) {
        let history = self.core.history();
        let marks = Arc::clone(&self.history_marks);
        self.spawn_now(reply, async move {
            if history.clear().await.map_err(history_error)? > 0 {
                marks.changed();
            }
            Ok(Value::Null)
        });
    }

    pub(super) fn history_mark_seen(&mut self, reply: Reply) {
        let settings = self.core.settings();
        let marks = Arc::clone(&self.history_marks);
        self.spawn_now(reply, async move { marks.mark_seen(&settings).await });
    }
}
