use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::auth::Clock;
use crate::error::StoreError;
use crate::events::{CoreEvent, EventBus};
use crate::history::db::{self, Retention};
use crate::history::entry::{
    HistoryId, HistoryPage, HistoryQuery, MAX_NAME_CHARS, MAX_PEER_CHARS, NewEntry, clean,
    collapse_whitespace,
};
use crate::store::Store;

pub const MAX_PAGE_ENTRIES: usize = 200;
pub const MAX_SEARCH_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryLimits {
    pub max_entries: usize,
    pub max_age: Duration,
}

impl HistoryLimits {
    pub const DEFAULT_MAX_ENTRIES: usize = 10_000;
    pub const DEFAULT_MAX_AGE: Duration = Duration::from_secs(365 * 24 * 3600);
}

impl Default for HistoryLimits {
    fn default() -> HistoryLimits {
        HistoryLimits {
            max_entries: Self::DEFAULT_MAX_ENTRIES,
            max_age: Self::DEFAULT_MAX_AGE,
        }
    }
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum HistoryError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("history limits must keep at least one entry for a positive time")]
    InvalidLimits,
    #[error("the page size must be between 1 and {MAX_PAGE_ENTRIES}")]
    InvalidPageSize,
    #[error(
        "the search text must be at most {MAX_SEARCH_CHARS} characters without control characters"
    )]
    InvalidSearch,
    #[error("the call start time is not representable")]
    InvalidTime,
    #[error("the system clock is set before 1970")]
    ClockBeforeEpoch,
}

impl From<rusqlite::Error> for HistoryError {
    fn from(error: rusqlite::Error) -> HistoryError {
        HistoryError::Store(StoreError::Sqlite(error))
    }
}

#[derive(Clone)]
pub struct History {
    store: Store,
    bus: EventBus,
    clock: Arc<dyn Clock>,
    limits: HistoryLimits,
}

impl fmt::Debug for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

fn millis(time: SystemTime) -> Result<i64, HistoryError> {
    let elapsed = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| HistoryError::ClockBeforeEpoch)?;
    i64::try_from(elapsed.as_millis()).map_err(|_| HistoryError::InvalidTime)
}

impl History {
    pub(crate) fn new(
        store: Store,
        bus: EventBus,
        clock: Arc<dyn Clock>,
        limits: HistoryLimits,
    ) -> Result<History, HistoryError> {
        if limits.max_entries == 0
            || limits.max_age.is_zero()
            || i64::try_from(limits.max_entries).is_err()
            || i64::try_from(limits.max_age.as_millis()).is_err()
        {
            return Err(HistoryError::InvalidLimits);
        }
        Ok(History::build(store, bus, clock, limits))
    }

    pub(crate) fn build(
        store: Store,
        bus: EventBus,
        clock: Arc<dyn Clock>,
        limits: HistoryLimits,
    ) -> History {
        History {
            store,
            bus,
            clock,
            limits,
        }
    }

    pub fn limits(&self) -> HistoryLimits {
        self.limits
    }

    fn retention(&self) -> Result<Retention, HistoryError> {
        let now = millis(self.clock.wall())?;
        let age = i64::try_from(self.limits.max_age.as_millis()).unwrap_or(i64::MAX);
        Ok(Retention {
            max_entries: i64::try_from(self.limits.max_entries).unwrap_or(i64::MAX),
            oldest_ms: now.saturating_sub(age),
        })
    }

    pub async fn record(&self, entry: NewEntry) -> Result<bool, HistoryError> {
        let started_ms = millis(entry.started)?;
        let entry = NewEntry {
            peer: clean(&entry.peer, MAX_PEER_CHARS),
            display_name: entry
                .display_name
                .map(|name| clean(&name, MAX_NAME_CHARS))
                .filter(|name| !name.is_empty()),
            ..entry
        };
        let retention = self.retention()?;
        let kind = entry.kind;
        let recorded = self
            .store
            .call(move |conn| Ok(db::insert(conn, &entry, started_ms, retention)?))
            .await?;
        if recorded.kept {
            tracing::info!(kind = kind.label(), "call recorded in the history");
        }
        if recorded.changed() {
            self.bus.publish(CoreEvent::HistoryChanged);
        }
        Ok(recorded.kept)
    }

    pub async fn page(&self, query: HistoryQuery) -> Result<HistoryPage, HistoryError> {
        if !(1..=MAX_PAGE_ENTRIES).contains(&query.limit) {
            return Err(HistoryError::InvalidPageSize);
        }
        let search = match query.search.as_deref().map(normalise) {
            Some(Ok(text)) if !text.is_empty() => Some(text),
            Some(Err(error)) => return Err(error),
            _ => None,
        };
        let retention = self.retention()?;
        let (limit, after) = (query.limit, query.after);
        let (page, pruned) = self
            .store
            .call(move |conn| Ok(db::page(conn, search.as_deref(), limit, after, retention)?))
            .await?;
        if pruned > 0 {
            self.bus.publish(CoreEvent::HistoryChanged);
        }
        Ok(page)
    }

    pub async fn delete(&self, id: HistoryId) -> Result<bool, HistoryError> {
        let removed = self
            .store
            .call(move |conn| Ok(db::delete(conn, id)?))
            .await?;
        if removed {
            self.bus.publish(CoreEvent::HistoryChanged);
        }
        Ok(removed)
    }

    pub async fn clear(&self) -> Result<usize, HistoryError> {
        let removed = self.store.call(|conn| Ok(db::clear(conn)?)).await?;
        if removed > 0 {
            self.bus.publish(CoreEvent::HistoryChanged);
        }
        Ok(removed)
    }

    pub async fn purge_issuer(&self, issuer: &str) -> Result<usize, HistoryError> {
        let issuer = issuer.to_owned();
        let removed = self
            .store
            .call(move |conn| Ok(db::purge_issuer(conn, &issuer)?))
            .await?;
        if removed > 0 {
            self.bus.publish(CoreEvent::HistoryChanged);
        }
        Ok(removed)
    }
}

fn normalise(text: &str) -> Result<String, HistoryError> {
    let collapsed = collapse_whitespace(text);
    if collapsed.chars().any(char::is_control) || collapsed.chars().count() > MAX_SEARCH_CHARS {
        return Err(HistoryError::InvalidSearch);
    }
    Ok(collapsed)
}
