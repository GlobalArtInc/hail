create table signing_key (
    org_id uuid not null references organisation (id),
    kid text not null check (kid ~ '^[A-Za-z0-9_-]{43}$'),
    public_key bytea not null check (octet_length(public_key) = 32),
    secret_ref text not null check (secret_ref <> ''),
    status text not null default 'active' check (status in ('active', 'retired')),
    created_at timestamptz not null default now(),
    retire_after timestamptz not null,
    retired_at timestamptz,
    delete_after timestamptz,
    primary key (org_id, kid),
    unique (org_id, public_key),
    check ((status = 'retired') = (retired_at is not null)),
    check ((status = 'retired') = (delete_after is not null))
);

create unique index signing_key_active_key on signing_key (org_id) where status = 'active';
create index signing_key_delete_idx on signing_key (org_id, delete_after) where status = 'retired';
