use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use hail_core::directory::{DirectoryEntry, DirectoryPage};
use hail_core::history::{Entry, HistoryKind, HistoryPage};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryKindWire {
    Outgoing,
    Answered,
    Missed,
    Rejected,
}

impl HistoryKindWire {
    fn of(kind: HistoryKind) -> Option<HistoryKindWire> {
        match kind {
            HistoryKind::Outgoing => Some(HistoryKindWire::Outgoing),
            HistoryKind::Answered => Some(HistoryKindWire::Answered),
            HistoryKind::Missed => Some(HistoryKindWire::Missed),
            HistoryKind::Rejected => Some(HistoryKindWire::Rejected),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntryWire {
    pub id: String,
    pub kind: HistoryKindWire,
    pub peer: String,
    pub display_name: Option<String>,
    pub account_id: String,
    pub started_at_ms: u64,
    pub duration_ms: u64,
    pub connected: bool,
    pub reason: String,
    pub sip_status: Option<u16>,
}

impl fmt::Debug for HistoryEntryWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryEntryWire")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("duration_ms", &self.duration_ms)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPageWire {
    pub entries: Vec<HistoryEntryWire>,
    pub next_cursor: Option<String>,
}

impl fmt::Debug for HistoryPageWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryPageWire")
            .field("entries", &self.entries)
            .field("more", &self.next_cursor.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownHistoryKind;

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |elapsed| {
        u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
    })
}

impl HistoryEntryWire {
    pub fn from_core(entry: Entry) -> Result<HistoryEntryWire, UnknownHistoryKind> {
        Ok(HistoryEntryWire {
            id: entry.id.get().to_string(),
            kind: HistoryKindWire::of(entry.kind).ok_or(UnknownHistoryKind)?,
            peer: entry.peer,
            display_name: entry.display_name,
            account_id: entry.account.id().to_owned(),
            started_at_ms: millis(entry.started),
            duration_ms: u64::try_from(entry.duration.as_millis()).unwrap_or(u64::MAX),
            connected: entry.connected,
            reason: entry.reason,
            sip_status: entry.sip_status,
        })
    }
}

impl HistoryPageWire {
    pub fn from_core(page: HistoryPage) -> Result<HistoryPageWire, UnknownHistoryKind> {
        Ok(HistoryPageWire {
            entries: page
                .entries
                .into_iter()
                .map(HistoryEntryWire::from_core)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next.map(|cursor| cursor.to_string()),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntryWire {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub email: Option<String>,
    pub department: Option<String>,
    pub avatar: Option<String>,
    pub source: String,
}

impl fmt::Debug for DirectoryEntryWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectoryEntryWire")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

impl From<DirectoryEntry> for DirectoryEntryWire {
    fn from(entry: DirectoryEntry) -> DirectoryEntryWire {
        DirectoryEntryWire {
            id: entry.id,
            name: entry.name,
            extensions: entry.extensions,
            email: entry.email,
            department: entry.department,
            avatar: entry.avatar,
            source: entry.source,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum DirectorySearchWire {
    Ok {
        entries: Vec<DirectoryEntryWire>,
        next_cursor: Option<String>,
    },
    RateLimited {
        retry_after_secs: u64,
    },
    Unavailable {
        retry_after_secs: Option<u64>,
    },
    Superseded,
}

impl fmt::Debug for DirectorySearchWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DirectorySearchWire::Ok {
                entries,
                next_cursor,
            } => f
                .debug_struct("Ok")
                .field("entries", entries)
                .field("more", &next_cursor.is_some())
                .finish(),
            DirectorySearchWire::RateLimited { retry_after_secs } => f
                .debug_struct("RateLimited")
                .field("retry_after_secs", retry_after_secs)
                .finish(),
            DirectorySearchWire::Unavailable { retry_after_secs } => f
                .debug_struct("Unavailable")
                .field("retry_after_secs", retry_after_secs)
                .finish(),
            DirectorySearchWire::Superseded => f.write_str("Superseded"),
        }
    }
}

impl From<DirectoryPage> for DirectorySearchWire {
    fn from(page: DirectoryPage) -> DirectorySearchWire {
        DirectorySearchWire::Ok {
            entries: page.entries.into_iter().map(Into::into).collect(),
            next_cursor: page.next.map(|cursor| cursor.token().to_owned()),
        }
    }
}
