CREATE TABLE settings (
    key TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('text', 'int', 'float', 'bool')),
    value TEXT NOT NULL
) STRICT;
