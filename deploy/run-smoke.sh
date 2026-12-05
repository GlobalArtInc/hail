#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
: "${HAIL_IMAGE:?set HAIL_IMAGE to the server image to test}"
port="${HAIL_PORT:-18080}"
project="${HAIL_SMOKE_PROJECT:-hail-smoke-$$}"
admin_email="smoke-admin@example.com"
work="$(mktemp -d)"

export HAIL_PORT="$port"
export HAIL_BIND=127.0.0.1
export HAIL_PUBLIC_URL="http://127.0.0.1:$port"
export HAIL_ADMIN_EMAIL="$admin_email"
export HAIL_SECRETS_DIR="$work/secrets"

compose() {
    podman compose --profile tools --project-name "$project" --file "$repo/deploy/compose.yaml" "$@"
}

cleanup() {
    local status=$?
    if [ "$status" -ne 0 ]; then
        compose logs --tail 100 >&2 || true
    fi
    compose down --volumes --timeout 10 >/dev/null 2>&1 || true
    chmod -R u+w "$work" 2>/dev/null || true
    rm -rf "$work"
    exit "$status"
}
trap cleanup EXIT

"$repo/deploy/make-secrets.sh" "$HAIL_SECRETS_DIR"

compose up --detach postgres
compose run --rm -T admin-init
compose up --detach server

"$repo/deploy/check-runtime.sh" "$HAIL_SECRETS_DIR" "$project"
"$repo/deploy/smoke.sh" "$HAIL_PUBLIC_URL" "$admin_email" "$HAIL_SECRETS_DIR/admin_password"

compose stop --timeout 45 server postgres
for service in server postgres; do
    id="$(podman ps --all --quiet \
        --filter "label=com.docker.compose.project=$project" \
        --filter "label=com.docker.compose.service=$service")"
    code="$(podman inspect --format '{{.State.ExitCode}}' "$id")"
    [ "$code" = "0" ] || {
        echo "smoke: $service exited with $code on shutdown" >&2
        exit 1
    }
done
echo "smoke: clean shutdown, both containers exited with 0"
