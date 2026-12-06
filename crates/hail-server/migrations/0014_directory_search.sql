create extension if not exists pg_trgm;

create index app_user_directory_idx on app_user using gin (
    (lower(' ' || coalesce(display_name, '') || ' ' || email || ' ' || coalesce(case when jsonb_typeof(attributes -> 'department') = 'string' then attributes ->> 'department' end, ''))) gin_trgm_ops
);

create index sip_account_directory_idx on sip_account using gin (
    (lower(substring(aor from '^[sS][iI][pP][sS]?:([^;:@]+)[^@]*@[^@]*$'))) gin_trgm_ops
);
