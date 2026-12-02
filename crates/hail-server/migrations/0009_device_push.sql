alter table device
    add column push_handle text check (push_handle <> ''),
    add column hpke_public_key bytea check (octet_length(hpke_public_key) = 32),
    add column hpke_suite text check (hpke_suite in ('x25519-sha256-chacha20poly1305')),
    add constraint device_push_complete check (num_nonnulls(push_handle, hpke_public_key, hpke_suite) in (0, 3));
