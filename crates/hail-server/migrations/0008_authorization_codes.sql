create table authorization_code (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    hash bytea not null check (octet_length(hash) = 32),
    client_id text not null check (client_id in ('hail-desktop', 'hail-ios', 'hail-android', 'hail-cli', 'hail-console')),
    user_id uuid not null,
    code_challenge text not null check (code_challenge ~ '^[A-Za-z0-9_-]{43}$'),
    device_id uuid,
    redirect_uri text check (redirect_uri <> ''),
    created_at timestamptz not null,
    expires_at timestamptz not null,
    consumed_at timestamptz,
    failed_attempts integer not null default 0 check (failed_attempts between 0 and 100),
    session_id uuid,
    unique (org_id, id),
    unique (org_id, hash),
    check (expires_at > created_at),
    check (session_id is null or consumed_at is not null),
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade,
    foreign key (org_id, session_id) references session (org_id, id)
);

create index authorization_code_expiry_idx on authorization_code (org_id, expires_at);
