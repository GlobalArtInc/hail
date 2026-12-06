#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: $0 SECRETS_DIR [postgres_password database_url kek admin_password]..." >&2
    exit 2
}

[ "$#" -ge 1 ] || usage
dir="$1"
shift
if [ "$#" -eq 0 ]; then
    set -- postgres_password database_url kek admin_password
fi

command -v openssl >/dev/null || {
    echo "openssl is required" >&2
    exit 1
}

umask 077
mkdir -p "$dir"
chmod 0700 "$dir"

write_new() {
    local name="$1" value="$2" target="$dir/$1"
    if [ -e "$target" ]; then
        echo "$target exists, left unchanged" >&2
        return 0
    fi
    printf '%s\n' "$value" >"$target"
    chmod 0400 "$target"
    echo "created $target" >&2
}

for name in "$@"; do
    case "$name" in
        postgres_password)
            write_new "$name" "$(openssl rand -hex 24)"
            ;;
        database_url)
            [ -r "$dir/postgres_password" ] || {
                echo "create postgres_password first" >&2
                exit 1
            }
            write_new "$name" "postgres://hail:$(tr -d '\n' <"$dir/postgres_password")@postgres:5432/hail"
            ;;
        kek)
            write_new "$name" "$(openssl rand -base64 32)"
            ;;
        admin_password)
            write_new "$name" "$(openssl rand -base64 18)"
            ;;
        *)
            usage
            ;;
    esac
done
