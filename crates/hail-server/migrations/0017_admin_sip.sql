alter table sip_server
    add column default_credential_mode text not null default 'static'
        check (default_credential_mode in ('static', 'edge', 'ephemeral')),
    add column version bigint not null default 1 check (version > 0);

alter table sip_account
    add column password_changed_at timestamptz,
    add column version bigint not null default 1 check (version > 0);

alter table assignment
    add column version bigint not null default 1 check (version > 0);

create trigger sip_server_next_version before update on sip_server
    for each row execute function next_row_version();
create trigger sip_account_next_version before update on sip_account
    for each row execute function next_row_version();
create trigger assignment_next_version before update on assignment
    for each row execute function next_row_version();

create unique index sip_account_server_aor_key on sip_account (org_id, sip_server_id, aor);

create index assignment_account_idx on assignment (org_id, account_id);
