use crate::store::events::Position;

const MAX_ID_DIGITS: usize = 19;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resync {
    Unknown,
    Expired,
}

impl Resync {
    pub fn reason(self) -> &'static str {
        match self {
            Resync::Unknown => "unknown_last_event_id",
            Resync::Expired => "expired_last_event_id",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    pub cursor: i64,
    pub resync: Option<Resync>,
}

fn parse_id(text: &str) -> Option<i64> {
    let canonical = !text.is_empty()
        && text.len() <= MAX_ID_DIGITS
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if canonical { text.parse().ok() } else { None }
}

pub fn start(requested: Option<&str>, position: Position) -> Start {
    let head = position.last_id;
    let resync = |reason| Start {
        cursor: head,
        resync: Some(reason),
    };
    let Some(text) = requested else {
        return Start {
            cursor: head,
            resync: None,
        };
    };
    let Some(id) = parse_id(text) else {
        return resync(Resync::Unknown);
    };
    if id > head {
        return resync(Resync::Unknown);
    }
    let first_kept = position.first_kept.unwrap_or(head.saturating_add(1));
    if id.saturating_add(1) < first_kept {
        return resync(Resync::Expired);
    }
    Start {
        cursor: id,
        resync: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(last_id: i64, first_kept: Option<i64>) -> Position {
        Position {
            last_id,
            first_kept,
        }
    }

    fn resumed(cursor: i64) -> Start {
        Start {
            cursor,
            resync: None,
        }
    }

    fn resynced(cursor: i64, reason: Resync) -> Start {
        Start {
            cursor,
            resync: Some(reason),
        }
    }

    #[test]
    fn without_a_last_id_the_stream_starts_at_the_head() {
        assert_eq!(start(None, at(7, Some(3))), resumed(7));
        assert_eq!(start(None, Position::default()), resumed(0));
    }

    #[test]
    fn a_kept_or_current_last_id_resumes_after_it() {
        assert_eq!(start(Some("2"), at(7, Some(3))), resumed(2));
        assert_eq!(start(Some("7"), at(7, Some(3))), resumed(7));
        assert_eq!(start(Some("7"), at(7, None)), resumed(7));
        assert_eq!(start(Some("0"), Position::default()), resumed(0));
    }

    #[test]
    fn a_last_id_whose_successor_was_dropped_needs_a_resync() {
        assert_eq!(
            start(Some("1"), at(7, Some(3))),
            resynced(7, Resync::Expired)
        );
        assert_eq!(start(Some("6"), at(7, None)), resynced(7, Resync::Expired));
    }

    #[test]
    fn an_unknown_or_malformed_last_id_needs_a_resync() {
        for text in [
            "8",
            "-1",
            "01",
            "1e3",
            " 1",
            "",
            "99999999999999999999",
            "9223372036854775808",
        ] {
            assert_eq!(
                start(Some(text), at(7, Some(3))),
                resynced(7, Resync::Unknown),
                "{text:?}"
            );
        }
    }
}
