CREATE TABLE manual_account (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    display_name TEXT,
    username TEXT NOT NULL,
    auth_user TEXT,
    domain TEXT NOT NULL,
    port INTEGER,
    transport TEXT NOT NULL CHECK (transport IN ('auto', 'udp', 'tcp', 'tls')),
    srtp TEXT NOT NULL CHECK (srtp IN ('off', 'optional', 'required'))
) STRICT;
