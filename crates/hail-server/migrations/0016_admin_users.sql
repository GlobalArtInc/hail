alter table app_user add column version bigint not null default 1 check (version > 0);
alter table app_group add column version bigint not null default 1 check (version > 0);
alter table device
    add column version bigint not null default 1 check (version > 0),
    add column revoked_by uuid,
    add constraint device_revoked_by_fkey foreign key (org_id, revoked_by) references app_user (org_id, id);

create trigger app_user_next_version before update on app_user
    for each row execute function next_row_version();
create trigger app_group_next_version before update on app_group
    for each row execute function next_row_version();
create trigger device_next_version before update on device
    for each row execute function next_row_version();

create unique index app_group_org_name_key on app_group (org_id, lower(name));
create index device_seen_idx on device (org_id, last_seen desc, id desc);
