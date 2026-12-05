alter table signin_session
    add column redirect_uri text check (redirect_uri <> '' and octet_length(redirect_uri) <= 2048),
    add column state text check (state <> '' and octet_length(state) <= 512),
    add column csrf_hash bytea check (octet_length(csrf_hash) = 32),
    add constraint signin_session_browser_check check (
        (redirect_uri is null and state is null and csrf_hash is null)
        or (redirect_uri is not null and state is not null and csrf_hash is not null)
    );
