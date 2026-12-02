create table device (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    client_id text not null check (client_id in ('hail-desktop', 'hail-ios', 'hail-android', 'hail-cli')),
    platform text not null,
    app_version text not null,
    core_version text not null,
    model text,
    os_version text,
    status text not null default 'active' check (status in ('active', 'revoked')),
    created_at timestamptz not null default now(),
    last_seen timestamptz not null default now(),
    revoked_at timestamptz,
    unique (org_id, id),
    unique (org_id, user_id, id),
    check ((status = 'revoked') = (revoked_at is not null)),
    foreign key (org_id, user_id) references app_user (org_id, id)
);

create table session (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    device_id uuid,
    client_id text not null check (client_id <> ''),
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    revoked_at timestamptz,
    unique (org_id, id),
    check ((device_id is null) = (client_id = 'hail-console')),
    check (expires_at > created_at),
    foreign key (org_id, user_id) references app_user (org_id, id),
    foreign key (org_id, user_id, device_id) references device (org_id, user_id, id)
);

create index session_user_idx on session (org_id, user_id);
create index session_device_idx on session (org_id, device_id) where device_id is not null;
create unique index session_live_per_device_key on session (org_id, device_id) where device_id is not null and revoked_at is null;

create table refresh_family (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    session_id uuid not null,
    current_hash bytea not null check (octet_length(current_hash) = 32),
    rotated_at timestamptz not null default now(),
    revoked_at timestamptz,
    created_at timestamptz not null default now(),
    unique (org_id, id),
    unique (org_id, session_id),
    unique (org_id, current_hash),
    foreign key (org_id, session_id) references session (org_id, id)
);
