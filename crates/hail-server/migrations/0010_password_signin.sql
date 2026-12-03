create table user_password (
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    hash text not null check (hash like '$argon2id$%' and length(hash) <= 512),
    must_change boolean not null default false,
    changed_at timestamptz not null,
    created_at timestamptz not null default now(),
    primary key (org_id, user_id),
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade
);

create table signin_session (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    session_hash bytea not null check (octet_length(session_hash) = 32),
    method_id text not null,
    user_id uuid,
    step text not null check (step ~ '^[a-z][a-z0-9_]{0,63}$'),
    client_id text not null check (client_id in ('hail-desktop', 'hail-ios', 'hail-android', 'hail-cli', 'hail-console')),
    code_challenge text not null check (code_challenge ~ '^[A-Za-z0-9_-]{43}$'),
    device_id uuid,
    credential_changed_at timestamptz,
    failed_inputs integer not null default 0 check (failed_inputs between 0 and 5),
    created_at timestamptz not null,
    last_used_at timestamptz not null,
    expires_at timestamptz not null,
    finished_at timestamptz,
    unique (org_id, id),
    unique (org_id, session_hash),
    check (expires_at > last_used_at),
    check (credential_changed_at is null or user_id is not null),
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade,
    foreign key (org_id, method_id) references auth_method (org_id, id) on delete cascade
);

create index signin_session_expiry_idx on signin_session (org_id, expires_at);
create index signin_session_finished_idx on signin_session (org_id, finished_at) where finished_at is not null;
create index signin_session_user_idx on signin_session (org_id, user_id) where user_id is not null;

create table signin_failure (
    org_id uuid not null references organisation (id),
    username_hash bytea not null check (octet_length(username_hash) = 32),
    window_start timestamptz not null,
    last_failure_at timestamptz not null,
    count integer not null check (count > 0),
    locked_until timestamptz,
    primary key (org_id, username_hash)
);

create index signin_failure_last_idx on signin_failure (org_id, last_failure_at);

create table signin_key (
    org_id uuid primary key references organisation (id),
    secret_ref text not null check (secret_ref ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'),
    created_at timestamptz not null default now()
);

create table known_network (
    org_id uuid not null references organisation (id),
    network_key bytea not null check (octet_length(network_key) = 32),
    user_id uuid not null,
    last_success_at timestamptz not null,
    primary key (org_id, network_key),
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade
);

create index known_network_user_idx on known_network (org_id, user_id, last_success_at);
create index known_network_last_idx on known_network (org_id, last_success_at);
