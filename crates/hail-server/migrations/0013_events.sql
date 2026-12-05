create table event_stream (
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    last_id bigint not null check (last_id > 0),
    primary key (org_id, user_id)
);

create table event (
    org_id uuid not null references organisation (id),
    user_id uuid not null,
    id bigint not null check (id > 0),
    kind text not null check (kind ~ '^[a-z][a-z0-9_]{0,63}$'),
    session_id uuid,
    device_id uuid,
    data jsonb check (jsonb_typeof(data) = 'object' and octet_length(data::text) <= 4096),
    created_at timestamptz not null,
    primary key (org_id, user_id, id),
    foreign key (org_id, user_id) references event_stream (org_id, user_id)
);

create index event_created_idx on event (org_id, created_at);

create function event_notify() returns trigger
language plpgsql
as $$
begin
    perform pg_notify('hail_events', new.user_id::text);
    return null;
end;
$$;

create trigger event_notify_after_insert
    after insert on event
    for each row execute function event_notify();
