#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "usage: $0 SECRETS_DIR COMPOSE_PROJECT" >&2
    exit 2
fi
secrets_dir="$1"
project="$2"
HEALTH_TIMEOUT_SECS="${HAIL_HEALTH_TIMEOUT_SECS:-180}"

fail() {
    echo "runtime check: $*" >&2
    exit 1
}

container_of() {
    local id
    id="$(podman ps --quiet \
        --filter "label=com.docker.compose.project=$project" \
        --filter "label=com.docker.compose.service=$1")"
    [ -n "$id" ] && [ "$(printf '%s\n' "$id" | wc -l)" -eq 1 ] || fail "expected one running $1 container, got: ${id:-none}"
    printf '%s\n' "$id"
}

inspect() {
    podman inspect --format "$2" "$1"
}

wait_healthy() {
    local id="$1" name="$2" deadline=$((SECONDS + HEALTH_TIMEOUT_SECS)) status
    while :; do
        status="$(inspect "$id" '{{.State.Health.Status}}' 2>/dev/null)" || fail "$name: the container has no health check"
        case "$status" in
            healthy) return 0 ;;
            unhealthy) fail "$name: the health check reports unhealthy" ;;
        esac
        [ "$SECONDS" -lt "$deadline" ] || fail "$name: not healthy after $HEALTH_TIMEOUT_SECS seconds, status is $status"
        sleep 2
    done
}

server="$(container_of server)"
postgres="$(container_of postgres)"

wait_healthy "$postgres" postgres
wait_healthy "$server" server

for id in "$server" "$postgres"; do
    [ "$(inspect "$id" '{{.HostConfig.ReadonlyRootfs}}')" = "true" ] || fail "$id: root filesystem is writable"
    inspect "$id" '{{.HostConfig.SecurityOpt}}' | grep -q 'no-new-privileges' || fail "$id: no-new-privileges is not set"
    inspect "$id" '{{range .Config.Env}}{{println .}}{{end}}' \
        | grep -E '^(HAIL_SECRETS_KEK|HAIL_DATABASE_URL|POSTGRES_PASSWORD)=' \
        && fail "$id: a secret value is in the environment"
done

[ "$(inspect "$server" '{{.BoundingCaps}}')" = "[]" ] || fail "server keeps capabilities"
[ "$(inspect "$postgres" '{{.BoundingCaps}}')" = "[CAP_CHOWN CAP_DAC_OVERRIDE CAP_FOWNER CAP_SETGID CAP_SETUID]" ] || fail "postgres capabilities are not the five it needs"
[ "$(inspect "$postgres" '{{len .HostConfig.PortBindings}}')" = "0" ] || fail "postgres publishes a port"

user="$(podman top "$server" user | tail -n +2 | sort -u)"
[ "$(printf '%s\n' "$user" | wc -l)" -eq 1 ] || fail "server processes run as several users: $user"
case "$user" in
    root | 0) fail "server runs as root" ;;
esac

podman top "$postgres" user | tail -n +2 | grep -qx postgres || fail "postgres does not run as its own user"

metrics="$(inspect "$server" '{{range $port, $bindings := .HostConfig.PortBindings}}{{$port}} {{end}}')"
case "$metrics" in
    *9090*) fail "server publishes the metrics port" ;;
esac

if find "$secrets_dir" -type f ! -perm 0400 | grep -q .; then
    fail "files in $secrets_dir with a mode other than 0400"
fi

for name in LICENSE THIRD_PARTY_LICENSES_SERVER.md; do
    listing="$(podman cp "$server:/usr/share/doc/hail/$name" - | tar -tvf -)" || fail "the image has no /usr/share/doc/hail/$name"
    [ "$(printf '%s\n' "$listing" | wc -l)" -eq 1 ] || fail "/usr/share/doc/hail/$name is not a single file"
    printf '%s\n' "$listing" | grep -Eq '^-r--r--r--[[:space:]]+0[/[:space:]]+0[[:space:]]' || fail "/usr/share/doc/hail/$name is not a root-owned 0444 file: $listing"
done

echo "runtime check: server and postgres are healthy, server runs as $user, root filesystems are read-only, postgres publishes no port, secrets are 0400, licence texts are root-owned and 0444"
