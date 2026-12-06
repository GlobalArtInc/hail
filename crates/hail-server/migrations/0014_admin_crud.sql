alter table app_user add column version bigint not null default 1 check (version > 0);
alter table app_group add column version bigint not null default 1 check (version > 0);
alter table device
    add column version bigint not null default 1 check (version > 0),
    add column revoked_by uuid,
    add constraint device_revoked_by_fkey foreign key (org_id, revoked_by) references app_user (org_id, id);

create function next_row_version() returns trigger
language plpgsql
as $$
begin
    new.version := old.version + 1;
    return new;
end;
$$;

create trigger app_user_next_version before update on app_user
    for each row execute function next_row_version();
create trigger app_group_next_version before update on app_group
    for each row execute function next_row_version();
create trigger device_next_version before update on device
    for each row execute function next_row_version();

create unique index app_group_org_name_key on app_group (org_id, lower(name));
create index device_seen_idx on device (org_id, last_seen desc, id desc);

create table idempotency_record (
    org_id uuid not null references organisation (id),
    session_id uuid not null,
    route text not null check (route <> ''),
    key uuid not null,
    fingerprint bytea not null check (octet_length(fingerprint) = 32),
    status smallint check (status between 200 and 299),
    response jsonb,
    created_at timestamptz not null,
    primary key (org_id, session_id, route, key),
    check ((status is null) = (response is null)),
    foreign key (org_id, session_id) references session (org_id, id) on delete cascade
);

create index idempotency_record_created_idx on idempotency_record (org_id, created_at);

create or replace function audit_event_reject_change() returns trigger
language plpgsql
as $$
begin
    if tg_op = 'DELETE' then
        if old.at < now() - interval '30 days' then
            return old;
        end if;
    end if;
    raise exception 'audit_event is append-only' using errcode = 'restrict_violation';
end;
$$;
