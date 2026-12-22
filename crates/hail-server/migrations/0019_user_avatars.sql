create table user_avatar (
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    source text not null check (source in ('upload', 'gravatar')),
    image bytea check (image is null or octet_length(image) <= 262144),
    version text not null check (version ~ '^[hg][0-9a-f]{16}$'),
    email_sha256 text,
    etag text,
    checked_at timestamptz not null default now(),
    updated_by uuid,
    primary key (org_id, user_id, source),
    foreign key (org_id, user_id) references app_user (org_id, id) on delete cascade,
    check (source = 'gravatar' or image is not null)
);
