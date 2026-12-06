alter table policy
    add column version bigint not null default 1 check (version >= 0);

alter table auth_method
    add column version bigint not null default 1 check (version >= 1);

create trigger policy_next_version before update on policy
    for each row execute function next_row_version();
create trigger auth_method_next_version before update on auth_method
    for each row execute function next_row_version();

alter table session
    add column lifetime_ends_at timestamptz,
    add constraint session_lifetime_check check (lifetime_ends_at is null or lifetime_ends_at > created_at);
