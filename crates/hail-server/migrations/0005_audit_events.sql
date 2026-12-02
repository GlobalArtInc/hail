create table audit_event (
    id uuid primary key,
    org_id uuid not null references organisation (id),
    at timestamptz not null default now(),
    actor text not null check (actor <> ''),
    action text not null check (action <> ''),
    target text,
    details jsonb not null default '{}' check (jsonb_typeof(details) = 'object')
);

create index audit_event_time_idx on audit_event (org_id, at desc, id desc);

create function audit_event_reject_change() returns trigger
language plpgsql
as $$
begin
    raise exception 'audit_event is append-only' using errcode = 'restrict_violation';
end;
$$;

create trigger audit_event_no_update_or_delete
    before update or delete on audit_event
    for each row execute function audit_event_reject_change();

create trigger audit_event_no_truncate
    before truncate on audit_event
    for each statement execute function audit_event_reject_change();
