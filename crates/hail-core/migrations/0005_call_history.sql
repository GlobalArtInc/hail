CREATE TABLE call_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    call_id INTEGER NOT NULL,
    started_ms INTEGER NOT NULL,
    issuer TEXT,
    account_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('outgoing', 'answered', 'missed', 'rejected')),
    peer TEXT NOT NULL,
    display_name TEXT,
    search_text TEXT NOT NULL,
    connected INTEGER NOT NULL CHECK (connected IN (0, 1)),
    duration_ms INTEGER NOT NULL CHECK (duration_ms >= 0),
    reason TEXT NOT NULL,
    sip_status INTEGER,
    UNIQUE (call_id, started_ms)
) STRICT;

CREATE INDEX call_history_by_time ON call_history (started_ms DESC, id DESC);

CREATE INDEX call_history_by_issuer ON call_history (issuer);
