alter table sip_server
    add column default_credential_mode text not null default 'static'
        check (default_credential_mode in ('static', 'edge', 'ephemeral')),
    add column revision bigint not null default 1 check (revision > 0);

alter table sip_account
    add column password_changed_at timestamptz,
    add column revision bigint not null default 1 check (revision > 0);

create unique index sip_account_server_aor_key on sip_account (org_id, sip_server_id, aor);

create index assignment_account_idx on assignment (org_id, account_id);

alter table assignment
    add column revision bigint not null default 1 check (revision > 0);

create table admin_idempotency (
    org_id uuid not null references organisation (id),
    session_id uuid not null,
    key uuid not null,
    fingerprint bytea not null check (octet_length(fingerprint) = 32),
    status integer check (status between 200 and 299),
    response jsonb,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    primary key (org_id, session_id, key),
    check ((status is null) = (response is null)),
    check (expires_at > created_at),
    foreign key (org_id, session_id) references session (org_id, id) on delete cascade
);

create index admin_idempotency_expiry_idx on admin_idempotency (org_id, expires_at);
