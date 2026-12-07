use std::time::{Duration, UNIX_EPOCH};

use rusqlite::{Connection, Row, params, params_from_iter};

use crate::history::entry::{
    Entry, HistoryAccount, HistoryCursor, HistoryId, HistoryKind, HistoryPage, NewEntry,
    search_text,
};

const COLUMNS: &str = "id, call_id, started_ms, issuer, account_id, kind, peer, display_name, \
                       connected, duration_ms, reason, sip_status";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Retention {
    pub(crate) max_entries: i64,
    pub(crate) oldest_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub(crate) kept: bool,
    pub(crate) pruned_others: usize,
}

impl Recorded {
    pub(crate) fn changed(self) -> bool {
        self.kept || self.pruned_others > 0
    }
}

pub(crate) fn insert(
    conn: &mut Connection,
    entry: &NewEntry,
    started_ms: i64,
    retention: Retention,
) -> Result<Recorded, rusqlite::Error> {
    let tx = conn.transaction()?;
    let duration_ms = i64::try_from(entry.duration.as_millis()).unwrap_or(i64::MAX);
    let search = search_text(&entry.peer, entry.display_name.as_deref());
    let inserted = tx.execute(
        "INSERT INTO call_history (call_id, started_ms, issuer, account_id, kind, peer, \
         display_name, search_text, connected, duration_ms, reason, sip_status) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT (call_id, started_ms) DO NOTHING",
        params![
            i64::try_from(entry.call_id).unwrap_or(i64::MAX),
            started_ms,
            entry.account.issuer,
            entry.account.id,
            entry.kind.label(),
            entry.peer,
            entry.display_name,
            search,
            entry.connected,
            duration_ms,
            entry.reason,
            entry.sip_status,
        ],
    )?;
    if inserted != 1 {
        return Ok(Recorded {
            kept: false,
            pruned_others: 0,
        });
    }
    let id = tx.last_insert_rowid();
    let pruned = prune(&tx, retention)?;
    let kept: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM call_history WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )?;
    tx.commit()?;
    Ok(Recorded {
        kept,
        pruned_others: pruned.saturating_sub(usize::from(!kept)),
    })
}

pub(crate) fn prune(conn: &Connection, retention: Retention) -> Result<usize, rusqlite::Error> {
    let aged = conn.execute(
        "DELETE FROM call_history WHERE started_ms < ?1",
        [retention.oldest_ms],
    )?;
    let surplus = conn.execute(
        "DELETE FROM call_history WHERE id IN (SELECT id FROM call_history \
         ORDER BY started_ms DESC, id DESC LIMIT -1 OFFSET ?1)",
        [retention.max_entries],
    )?;
    Ok(aged + surplus)
}

pub(crate) fn page(
    conn: &mut Connection,
    search: Option<&str>,
    limit: usize,
    after: Option<HistoryCursor>,
    retention: Retention,
) -> Result<(HistoryPage, usize), rusqlite::Error> {
    let pruned = match after {
        None => prune(conn, retention)?,
        Some(_) => 0,
    };
    let mut sql = format!("SELECT {COLUMNS} FROM call_history WHERE 1 = 1");
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(cursor) = after {
        sql.push_str(" AND (started_ms < ? OR (started_ms = ? AND id < ?))");
        values.push(cursor.started_ms.into());
        values.push(cursor.started_ms.into());
        values.push(cursor.id.into());
    }
    if let Some(search) = search {
        sql.push_str(" AND instr(search_text, ?) > 0");
        values.push(search.to_lowercase().into());
    }
    sql.push_str(" ORDER BY started_ms DESC, id DESC LIMIT ?");
    values.push(
        i64::try_from(limit.saturating_add(1))
            .unwrap_or(i64::MAX)
            .into(),
    );
    let mut statement = conn.prepare(&sql)?;
    let mut entries = statement
        .query_map(params_from_iter(values), read)?
        .collect::<Result<Vec<(Entry, i64)>, _>>()?;
    let more = entries.len() > limit;
    entries.truncate(limit);
    let next = if more {
        entries.last().map(|(entry, started_ms)| HistoryCursor {
            started_ms: *started_ms,
            id: entry.id.get(),
        })
    } else {
        None
    };
    Ok((
        HistoryPage {
            entries: entries.into_iter().map(|(entry, _)| entry).collect(),
            next,
        },
        pruned,
    ))
}

fn read(row: &Row<'_>) -> Result<(Entry, i64), rusqlite::Error> {
    let started_ms: i64 = row.get(2)?;
    let kind: String = row.get(5)?;
    let kind = HistoryKind::from_label(&kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            5,
            rusqlite::types::Type::Text,
            "unknown call history kind".into(),
        )
    })?;
    let call_id: i64 = row.get(1)?;
    let duration_ms: i64 = row.get(9)?;
    let sip_status: Option<i64> = row.get(11)?;
    let started = UNIX_EPOCH + Duration::from_millis(u64::try_from(started_ms).unwrap_or(0));
    Ok((
        Entry {
            id: HistoryId(row.get(0)?),
            call_id: u64::try_from(call_id).unwrap_or(0),
            account: HistoryAccount {
                issuer: row.get(3)?,
                id: row.get(4)?,
            },
            kind,
            peer: row.get(6)?,
            display_name: row.get(7)?,
            started,
            duration: Duration::from_millis(u64::try_from(duration_ms).unwrap_or(0)),
            connected: row.get(8)?,
            reason: row.get(10)?,
            sip_status: sip_status.and_then(|status| u16::try_from(status).ok()),
        },
        started_ms,
    ))
}

pub(crate) fn delete(conn: &Connection, id: HistoryId) -> Result<bool, rusqlite::Error> {
    Ok(conn.execute("DELETE FROM call_history WHERE id = ?1", [id.get()])? == 1)
}

pub(crate) fn clear(conn: &Connection) -> Result<usize, rusqlite::Error> {
    conn.execute("DELETE FROM call_history", [])
}

pub(crate) fn purge_issuer(conn: &Connection, issuer: &str) -> Result<usize, rusqlite::Error> {
    conn.execute("DELETE FROM call_history WHERE issuer = ?1", [issuer])
}
