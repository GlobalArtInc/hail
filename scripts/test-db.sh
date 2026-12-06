#!/usr/bin/env bash
set -euo pipefail

NAME="${HAIL_TEST_DB_CONTAINER:-hail-test-db}"
IMAGE="${HAIL_TEST_DB_IMAGE:-docker.io/library/postgres:17}"
USER_NAME="postgres"
PASSWORD="postgres"
DB_URL=""

usage() {
    echo "usage: $0 up|down|run-tests" >&2
    exit 2
}

db_start() {
    if podman container exists "$NAME"; then
        echo "container $NAME already exists; run '$0 down' first" >&2
        return 1
    fi
    podman run --detach --rm \
        --name "$NAME" \
        --env POSTGRES_USER="$USER_NAME" \
        --env POSTGRES_PASSWORD="$PASSWORD" \
        --publish 127.0.0.1::5432 \
        "$IMAGE" >/dev/null || return 1
    trap db_down EXIT

    local attempt
    for attempt in $(seq 1 60); do
        if podman exec "$NAME" pg_isready --host 127.0.0.1 --username "$USER_NAME" >/dev/null 2>&1; then
            break
        fi
        if [ "$attempt" -eq 60 ]; then
            echo "postgres did not become ready in time" >&2
            return 1
        fi
        sleep 1
    done

    local mapping port
    mapping="$(podman port "$NAME" 5432/tcp)" || return 1
    port="${mapping##*:}"
    DB_URL="postgres://$USER_NAME:$PASSWORD@127.0.0.1:$port/postgres"
}

db_down() {
    if podman container exists "$NAME"; then
        podman stop --time 5 "$NAME" >/dev/null
        podman rm --force --ignore "$NAME" >/dev/null
    fi
}

db_up() {
    db_start
    trap - EXIT
    echo "$DB_URL"
}

run_tests() {
    NAME="${HAIL_TEST_DB_CONTAINER:-hail-test-db-$$}"
    db_start
    echo "test database ready: HAIL_TEST_DATABASE_URL=$DB_URL" >&2
    HAIL_TEST_DATABASE_URL="$DB_URL" cargo test -p hail-server --no-fail-fast -- --include-ignored
}

case "${1:-}" in
    up) db_up ;;
    down) db_down ;;
    run-tests) run_tests ;;
    *) usage ;;
esac
