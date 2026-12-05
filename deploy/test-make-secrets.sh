#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'chmod -R u+w "$work"; rm -rf "$work"' EXIT
dir="$work/secrets"

fail() {
    echo "make-secrets test: $*" >&2
    exit 1
}

mode_of() {
    ls -ld "$1" | cut -c1-10
}

grep -q '^umask 077$' "$here/make-secrets.sh" || fail "make-secrets.sh must set umask 077 before it writes a file"

"$here/make-secrets.sh" "$dir" 2>/dev/null

[ "$(mode_of "$dir")" = "drwx------" ] || fail "the directory is not 0700"
for name in postgres_password database_url kek admin_password; do
    [ -f "$dir/$name" ] || fail "$name was not created"
    [ "$(mode_of "$dir/$name")" = "-r--------" ] || fail "$name is not 0400"
done

password="$(tr -d '\n' <"$dir/postgres_password")"
[ "${#password}" -ge 32 ] || fail "the database password is shorter than 32 characters"
[ "$(cat "$dir/database_url")" = "postgres://hail:$password@postgres:5432/hail" ] || fail "database_url does not carry the database password"
[ "$(tr -d '\n' <"$dir/kek" | openssl base64 -d -A | wc -c | tr -d ' ')" = "32" ] || fail "kek is not 32 bytes of base64"
[ "$(tr -d '\n' <"$dir/admin_password" | wc -c | tr -d ' ')" -ge 12 ] || fail "the admin password is shorter than the server's minimum"

before="$(cat "$dir"/postgres_password "$dir"/database_url "$dir"/kek "$dir"/admin_password | openssl dgst -sha256)"
"$here/make-secrets.sh" "$dir" 2>/dev/null
after="$(cat "$dir"/postgres_password "$dir"/database_url "$dir"/kek "$dir"/admin_password | openssl dgst -sha256)"
[ "$before" = "$after" ] || fail "a second run changed an existing file"

mv "$dir/kek" "$dir/kek_previous"
"$here/make-secrets.sh" "$dir" kek 2>/dev/null
[ "$(mode_of "$dir/kek")" = "-r--------" ] || fail "the rotated kek is not 0400"
cmp -s "$dir/kek" "$dir/kek_previous" && fail "the new kek equals the previous one"

if "$here/make-secrets.sh" "$work/other" database_url 2>/dev/null; then
    fail "database_url was created without a database password"
fi

echo "make-secrets test: ok"
