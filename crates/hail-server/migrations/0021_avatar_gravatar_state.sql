alter table user_avatar
    add column failed_at timestamptz,
    add constraint user_avatar_failed_at_check check (source = 'gravatar' or failed_at is null);
