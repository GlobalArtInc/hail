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
