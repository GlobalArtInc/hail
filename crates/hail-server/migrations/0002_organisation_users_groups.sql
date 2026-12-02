create table organisation (
    id uuid primary key,
    name text not null check (name <> ''),
    slug text not null unique check (slug <> ''),
    domains text[] not null default '{}',
    created_at timestamptz not null default now()
);

create table app_user (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    email text not null check (email <> ''),
    display_name text,
    status text not null default 'active' check (status in ('active', 'disabled')),
    attributes jsonb not null default '{}' check (jsonb_typeof(attributes) = 'object'),
    must_change_password boolean not null default false,
    dev_seeded boolean not null default false,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (org_id, id)
);

create unique index app_user_org_email_key on app_user (org_id, lower(email));

create table app_group (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    name text not null check (name <> ''),
    source text not null default 'local' check (source in ('local', 'claim', 'ldap')),
    created_at timestamptz not null default now(),
    unique (org_id, id)
);

create table group_member (
    org_id uuid not null references organisation (id),
    group_id uuid not null,
    user_id uuid not null,
    created_at timestamptz not null default now(),
    primary key (org_id, group_id, user_id),
    foreign key (org_id, group_id) references app_group (org_id, id) on delete cascade,
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade
);

create index group_member_user_idx on group_member (org_id, user_id);

create table auth_method (
    org_id uuid not null references organisation (id),
    id text not null check (id ~ '^[a-z0-9][a-z0-9_-]{0,63}$'),
    kind text not null check (kind <> ''),
    label text not null,
    enabled boolean not null default true,
    position integer not null default 0,
    config jsonb not null default '{}' check (jsonb_typeof(config) = 'object'),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (org_id, id)
);

create index auth_method_order_idx on auth_method (org_id, position, id);

create table identity_link (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    method_id text not null,
    subject text not null check (subject <> ''),
    created_at timestamptz not null default now(),
    unique (org_id, id),
    unique (org_id, method_id, subject),
    foreign key (org_id, user_id) references app_user (org_id, id),
    foreign key (org_id, method_id) references auth_method (org_id, id)
);

create index identity_link_user_idx on identity_link (org_id, user_id);

create table admin_role (
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    role text not null check (role in ('admin')),
    created_at timestamptz not null default now(),
    primary key (org_id, user_id, role),
    foreign key (org_id, user_id) references app_user (org_id, id)
);
