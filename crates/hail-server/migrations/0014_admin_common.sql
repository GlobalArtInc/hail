create function next_row_version() returns trigger
language plpgsql
as $$
begin
    new.version := old.version + 1;
    return new;
end;
$$;

create table admin_idempotency (
    org_id uuid not null references organisation (id),
    session_id uuid not null,
    key uuid not null,
    fingerprint bytea not null check (octet_length(fingerprint) = 32),
    status integer check (status between 200 and 299),
    response jsonb,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    primary key (org_id, session_id, key),
    check ((status is null) = (response is null)),
    check (expires_at > created_at),
    foreign key (org_id, session_id) references session (org_id, id) on delete cascade
);

create index admin_idempotency_expiry_idx on admin_idempotency (org_id, expires_at);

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
