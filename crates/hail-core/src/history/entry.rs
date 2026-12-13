use std::fmt;
use std::str::FromStr;
use std::time::{Duration, SystemTime};

use crate::call_model::{CallRecord, Direction, EndReason};

const ESCAPED_HASH: &str = "%23";

pub const MAX_PEER_CHARS: usize = 512;
pub const MAX_NAME_CHARS: usize = 256;
pub const MAX_ACCOUNT_CHARS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HistoryKind {
    Outgoing,
    Answered,
    Missed,
    Rejected,
}

impl HistoryKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            HistoryKind::Outgoing => "outgoing",
            HistoryKind::Answered => "answered",
            HistoryKind::Missed => "missed",
            HistoryKind::Rejected => "rejected",
        }
    }

    pub(crate) fn from_label(label: &str) -> Option<HistoryKind> {
        match label {
            "outgoing" => Some(HistoryKind::Outgoing),
            "answered" => Some(HistoryKind::Answered),
            "missed" => Some(HistoryKind::Missed),
            "rejected" => Some(HistoryKind::Rejected),
            _ => None,
        }
    }

    pub fn of(direction: Direction, answered: bool, reason: &EndReason) -> HistoryKind {
        match direction {
            Direction::Outgoing => HistoryKind::Outgoing,
            Direction::Incoming if answered => HistoryKind::Answered,
            Direction::Incoming => match reason {
                EndReason::LocalHangup | EndReason::LocalReject => HistoryKind::Rejected,
                _ => HistoryKind::Missed,
            },
        }
    }
}

pub fn reason_label(reason: &EndReason) -> &'static str {
    match reason {
        EndReason::LocalHangup => "local_hangup",
        EndReason::LocalReject => "local_reject",
        EndReason::RemoteHangup => "remote_hangup",
        EndReason::Rejected { .. } => "rejected",
        EndReason::Busy => "busy",
        EndReason::NoAnswer => "no_answer",
        EndReason::Failed => "failed",
        EndReason::Network => "network",
        EndReason::AccountRemoved => "account_removed",
        EndReason::EngineShutdown => "engine_shutdown",
        EndReason::Transferred => "transferred",
        _ => "other",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAccount {
    pub(crate) issuer: Option<String>,
    pub(crate) id: String,
}

impl HistoryAccount {
    pub fn provisioned(issuer: &str, account_id: &str) -> HistoryAccount {
        HistoryAccount {
            issuer: Some(issuer.to_owned()),
            id: clean(account_id, MAX_ACCOUNT_CHARS),
        }
    }

    pub fn manual(account_id: &str) -> HistoryAccount {
        HistoryAccount {
            issuer: None,
            id: clean(account_id, MAX_ACCOUNT_CHARS),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn issuer(&self) -> Option<&str> {
        self.issuer.as_deref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallTiming {
    pub started: SystemTime,
    pub connected: Option<SystemTime>,
    pub ended: SystemTime,
}

#[derive(Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub call_id: u64,
    pub account: HistoryAccount,
    pub kind: HistoryKind,
    pub peer: String,
    pub display_name: Option<String>,
    pub started: SystemTime,
    pub duration: Duration,
    pub connected: bool,
    pub reason: String,
    pub sip_status: Option<u16>,
}

impl NewEntry {
    pub fn from_call(record: &CallRecord, account: HistoryAccount, timing: CallTiming) -> NewEntry {
        let duration = match (record.answered, timing.connected) {
            (true, Some(connected)) => timing
                .ended
                .duration_since(connected)
                .unwrap_or(Duration::ZERO),
            _ => Duration::ZERO,
        };
        NewEntry {
            call_id: record.call.get(),
            account,
            kind: HistoryKind::of(record.direction, record.answered, &record.reason),
            peer: record.peer.clone(),
            display_name: record.display_name.clone(),
            started: timing.started,
            duration,
            connected: record.answered,
            reason: reason_label(&record.reason).to_owned(),
            sip_status: record.sip_status.or(match record.reason {
                EndReason::Rejected { status } => Some(status),
                _ => None,
            }),
        }
    }
}

impl fmt::Debug for NewEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewEntry")
            .field("call_id", &self.call_id)
            .field("kind", &self.kind)
            .field("duration", &self.duration)
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HistoryId(pub(crate) i64);

impl HistoryId {
    pub fn get(self) -> i64 {
        self.0
    }

    pub fn new(value: i64) -> HistoryId {
        HistoryId(value)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: HistoryId,
    pub call_id: u64,
    pub account: HistoryAccount,
    pub kind: HistoryKind,
    pub peer: String,
    pub display_name: Option<String>,
    pub started: SystemTime,
    pub duration: Duration,
    pub connected: bool,
    pub reason: String,
    pub sip_status: Option<u16>,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("duration", &self.duration)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryCursor {
    pub(crate) started_ms: i64,
    pub(crate) id: i64,
}

impl fmt::Display for HistoryCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.started_ms, self.id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCursor;

impl fmt::Display for InvalidCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the history cursor is not valid")
    }
}

impl std::error::Error for InvalidCursor {}

impl FromStr for HistoryCursor {
    type Err = InvalidCursor;

    fn from_str(text: &str) -> Result<HistoryCursor, InvalidCursor> {
        let (started, id) = text.split_once('.').ok_or(InvalidCursor)?;
        Ok(HistoryCursor {
            started_ms: started.parse().map_err(|_| InvalidCursor)?,
            id: id.parse().map_err(|_| InvalidCursor)?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct HistoryQuery {
    pub search: Option<String>,
    pub limit: usize,
    pub after: Option<HistoryCursor>,
}

impl HistoryQuery {
    pub fn first(limit: usize) -> HistoryQuery {
        HistoryQuery {
            search: None,
            limit,
            after: None,
        }
    }
}

impl fmt::Debug for HistoryQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryQuery")
            .field("limit", &self.limit)
            .field("after", &self.after)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    pub entries: Vec<Entry>,
    pub next: Option<HistoryCursor>,
}

pub(crate) fn clean(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

pub(crate) fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn search_text(peer: &str, display_name: Option<&str>) -> String {
    let mut text = collapse_whitespace(peer).to_lowercase();
    if text.contains(ESCAPED_HASH) {
        let decoded = text.replace(ESCAPED_HASH, "#");
        text.push('\n');
        text.push_str(&decoded);
    }
    if let Some(name) = display_name {
        text.push('\n');
        text.push_str(&collapse_whitespace(name).to_lowercase());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_calls_split_into_answered_missed_and_rejected() {
        let kind =
            |direction, answered, reason: EndReason| HistoryKind::of(direction, answered, &reason);
        assert_eq!(
            kind(Direction::Incoming, true, EndReason::RemoteHangup),
            HistoryKind::Answered
        );
        assert_eq!(
            kind(Direction::Incoming, false, EndReason::RemoteHangup),
            HistoryKind::Missed
        );
        assert_eq!(
            kind(Direction::Incoming, false, EndReason::NoAnswer),
            HistoryKind::Missed
        );
        assert_eq!(
            kind(Direction::Incoming, false, EndReason::LocalReject),
            HistoryKind::Rejected
        );
        assert_eq!(
            kind(Direction::Incoming, false, EndReason::LocalHangup),
            HistoryKind::Rejected
        );
        assert_eq!(
            kind(Direction::Outgoing, false, EndReason::Busy),
            HistoryKind::Outgoing
        );
    }

    #[test]
    fn cursor_round_trips_through_its_text_form() {
        let cursor = HistoryCursor {
            started_ms: 1_700_000_000_123,
            id: 42,
        };
        assert_eq!(cursor.to_string().parse::<HistoryCursor>(), Ok(cursor));
        assert!("".parse::<HistoryCursor>().is_err());
        assert!("1.x".parse::<HistoryCursor>().is_err());
    }

    #[test]
    fn the_search_text_collapses_white_space_like_the_query() {
        assert_eq!(
            search_text("sip:1  00@x", Some("Ann \u{a0} Lee\u{2003}")),
            "sip:1 00@x\nann lee"
        );
    }

    #[test]
    fn the_search_text_also_holds_an_escaped_hash_as_typed() {
        let text = search_text("sip:*72%23@pbx.example:5062", None);
        assert_eq!(
            text,
            "sip:*72%23@pbx.example:5062\nsip:*72#@pbx.example:5062"
        );
        assert!(text.contains("*72#"));
        assert_eq!(
            search_text("sip:201@pbx.example", None),
            "sip:201@pbx.example"
        );
    }

    #[test]
    fn untrusted_text_loses_control_characters_and_is_bounded() {
        assert_eq!(clean("a\r\nb\u{0}c", 10), "abc");
        assert_eq!(clean("abcdef", 3), "abc");
    }
}
