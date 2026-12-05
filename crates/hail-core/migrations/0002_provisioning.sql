CREATE TABLE provisioning_profile (
    issuer TEXT PRIMARY KEY NOT NULL,
    body TEXT NOT NULL,
    etag TEXT,
    last_contact_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE provisioning_credential (
    issuer TEXT NOT NULL,
    account_id TEXT NOT NULL,
    auth_user TEXT NOT NULL,
    realm TEXT,
    account_digest TEXT NOT NULL,
    PRIMARY KEY (issuer, account_id)
) STRICT;
