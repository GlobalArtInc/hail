create table sip_server (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    label text,
    domain text not null check (domain <> ''),
    port integer check (port between 1 and 65535),
    settings jsonb not null default '{}' check (jsonb_typeof(settings) = 'object'),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (org_id, id)
);

create table sip_account (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    sip_server_id uuid not null,
    aor text not null check (aor <> ''),
    auth_user text,
    display_name text,
    call_display text,
    credential_mode text not null default 'static' check (credential_mode in ('static', 'edge', 'ephemeral')),
    secret_ref text,
    unique_user_per_registration boolean not null default false,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (org_id, id),
    foreign key (org_id, sip_server_id) references sip_server (org_id, id)
);

create index sip_account_server_idx on sip_account (org_id, sip_server_id);

create table assignment (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    account_id uuid not null,
    user_id uuid,
    group_id uuid,
    position integer not null default 0,
    created_at timestamptz not null default now(),
    unique (org_id, id),
    check (num_nonnulls(user_id, group_id) = 1),
    foreign key (org_id, account_id) references sip_account (org_id, id) on delete cascade,
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade,
    foreign key (org_id, group_id) references app_group (org_id, id) on delete cascade
);

create unique index assignment_account_user_key on assignment (org_id, account_id, user_id) where user_id is not null;
create unique index assignment_account_group_key on assignment (org_id, account_id, group_id) where group_id is not null;
create index assignment_user_idx on assignment (org_id, user_id, position) where user_id is not null;
create index assignment_group_idx on assignment (org_id, group_id, position) where group_id is not null;

create table policy (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    scope text not null check (scope in ('org', 'group', 'user')),
    scope_id uuid,
    group_id uuid generated always as (case when scope = 'group' then scope_id end) stored,
    user_id uuid generated always as (case when scope = 'user' then scope_id end) stored,
    settings jsonb not null default '{}' check (jsonb_typeof(settings) = 'object'),
    locked_keys text[] not null default '{}',
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (org_id, id),
    check ((scope = 'org') = (scope_id is null)),
    foreign key (org_id, group_id) references app_group (org_id, id) on delete cascade,
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade
);

create unique index policy_org_key on policy (org_id) where scope = 'org';
create unique index policy_target_key on policy (org_id, scope, scope_id) where scope_id is not null;
