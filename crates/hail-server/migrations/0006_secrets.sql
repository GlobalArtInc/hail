create table secret (
    org_id uuid not null references organisation (id),
    id uuid not null,
    purpose text not null check (purpose ~ '^[a-z0-9_.-]{1,64}$'),
    kek_id text not null check (kek_id ~ '^[0-9a-f]{16}$'),
    wrapped_dek bytea not null check (octet_length(wrapped_dek) = 48),
    dek_nonce bytea not null check (octet_length(dek_nonce) = 12),
    ciphertext bytea not null check (octet_length(ciphertext) between 16 and 65552),
    nonce bytea not null check (octet_length(nonce) = 12),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (org_id, id)
);

create index secret_kek_idx on secret (kek_id, org_id, id);
