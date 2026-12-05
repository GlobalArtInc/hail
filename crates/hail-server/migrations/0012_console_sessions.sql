alter table session
    add column console_secret_hash bytea check (octet_length(console_secret_hash) = 32),
    add constraint session_console_secret_check
        check (console_secret_hash is null or (client_id = 'hail-console' and device_id is null));

create unique index session_console_secret_key on session (org_id, console_secret_hash)
    where console_secret_hash is not null;
