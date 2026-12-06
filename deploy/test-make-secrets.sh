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

assert_silent() {
    local output="$1" name
    for name in postgres_password database_url kek admin_password; do
        [ -f "$dir/$name" ] || continue
        if printf '%s\n' "$output" | grep -qF -- "$(tr -d '\n' <"$dir/$name")"; then
            fail "the output of make-secrets.sh contains the value of $name"
        fi
    done
}

shim="$work/shim"
mkdir "$shim"
cat >"$shim/chmod" <<SHIM
#!/usr/bin/env bash
for target in "\$@"; do
    [ -e "\$target" ] && ls -ld "\$target" >>"$work/modes.log"
done
exec "$(command -v chmod)" "\$@"
SHIM
"$(command -v chmod)" +x "$shim/chmod"
(umask 000 && PATH="$shim:$PATH" "$here/make-secrets.sh" "$work/loose" >/dev/null 2>&1)
[ -s "$work/modes.log" ] || fail "the chmod shim saw nothing"
if cut -c5-10 "$work/modes.log" | grep -qv '^------$'; then
    fail "a secret file or directory was group or world accessible before chmod, under umask 000"
fi

output="$("$here/make-secrets.sh" "$dir" 2>&1)"
assert_silent "$output"

"$here/make-secrets.sh" "$work/second" >/dev/null 2>&1
for name in postgres_password kek admin_password; do
    cmp -s "$dir/$name" "$work/second/$name" && fail "$name is the same in two installations"
done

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
output="$("$here/make-secrets.sh" "$dir" kek 2>&1)"
assert_silent "$output"
[ "$(mode_of "$dir/kek")" = "-r--------" ] || fail "the rotated kek is not 0400"
cmp -s "$dir/kek" "$dir/kek_previous" && fail "the new kek equals the previous one"

if "$here/make-secrets.sh" "$work/other" database_url 2>/dev/null; then
    fail "database_url was created without a database password"
fi

echo "make-secrets test: ok"
