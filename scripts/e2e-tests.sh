#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
interop="$repo/interop"
fixtures="$repo/crates/hail-sip/tests/fixtures"
builder_image="localhost/hail-sip-lab-builder:local"
far_end_image="localhost/hail-interop-farend:local"
sipp_image="localhost/hail-e2e-sipp:local"
default_server_image="localhost/hail-server:e2e"
target_volume="${SIP_LAB_TARGET_VOLUME:-hail-sip-lab-target}"
registry_volume="${SIP_LAB_REGISTRY_VOLUME:-hail-sip-lab-registry}"
network="hail-interop_lab"
asterisk="hail-interop-asterisk"
toolchain="1.99.1"
project="${HAIL_E2E_PROJECT:-hail-t2}"
host_port="${HAIL_E2E_PORT:-18080}"
issuer="http://127.0.0.1:8080"
admin_email="e2e-admin@example.com"
report_dir="${E2E_REPORT_DIR:-$interop/.generated/e2e-report}"
wait_seconds="${E2E_WAIT_SECONDS:-180}"
step_wait_seconds="${HAIL_E2E_WAIT_SECONDS:-30}"
export PODMAN_COMPOSE_WARNING_LOGS=false

. "$repo/scripts/lab-lock.sh"
owned_file="$state_dir/owned-e2e"
secrets_dir="$state_dir/e2e-secrets"
logs_written=0

usage() {
    cat <<'USAGE'
usage: e2e-tests.sh [up|run|logs|down]

  (none)  bring the stack up, run the slice, write the logs, always bring everything down
  up      generate secrets, start the lab Asterisk, build the images, start Postgres, run
          'admin init', start the Hail server in production mode and wait until it is ready
  run     build hail-cli for Linux and run the end-to-end test against the running stack;
          exits 1 when a step fails
  logs    write the logs of the server and the PBX to the report directory and check that no
          generated secret is in them
  down    remove what 'up' created, including the generated secrets

The report goes to interop/.generated/e2e-report (E2E_REPORT_DIR): report.json, report.md,
the hail-cli logs, the SIPp trace and, from 'logs', the lab-logs directory.
HAIL_IMAGE names an existing server image; without it 'up' builds deploy/Containerfile.server.
HAIL_E2E_PORT is the host port of the server (default 18080), E2E_WAIT_SECONDS the start-up wait
(default 180), HAIL_E2E_WAIT_SECONDS the wait of one test step (default 30).
USAGE
}

compose() {
    podman compose --profile tools --project-name "$project" \
        --file "$repo/deploy/compose.yaml" --file "$interop/e2e/compose.yaml" "$@"
}

lab_compose() {
    podman compose -f "$interop/compose.yaml" "$@"
}

service_container() {
    podman ps --all --quiet \
        --filter "label=com.docker.compose.project=$project" \
        --filter "label=com.docker.compose.service=$1" | head -n 1
}

pbx_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' "$asterisk" 2>/dev/null || echo "missing -"
}

server_env() {
    export HAIL_IMAGE="${HAIL_IMAGE:-$default_server_image}"
    export HAIL_PUBLIC_URL="$issuer"
    export HAIL_ADMIN_EMAIL="$admin_email"
    export HAIL_SECRETS_DIR="$secrets_dir"
    export HAIL_BIND=127.0.0.1
    export HAIL_PORT="$host_port"
}

mask_secrets() {
    local file
    if [ "${GITHUB_ACTIONS:-}" != "true" ]; then
        return 0
    fi
    for file in "$secrets_dir"/*; do
        printf '::add-mask::%s\n' "$(tr -d '\r\n' <"$file")"
    done
}

make_secrets() {
    rm -rf "$secrets_dir"
    "$repo/deploy/make-secrets.sh" "$secrets_dir" >/dev/null
    (
        umask 077
        openssl rand -hex 16 >"$secrets_dir/user_password"
        printf 'Hail-%s\n' "$(openssl rand -hex 12)" >"$secrets_dir/admin_new_password"
    )
    chmod 0400 "$secrets_dir/user_password" "$secrets_dir/admin_new_password"
    mask_secrets
}

wait_for_server() {
    local deadline=$((SECONDS + wait_seconds)) path status
    for path in /readyz /.well-known/hail; do
        while :; do
            status="$(curl --silent --output /dev/null --write-out '%{http_code}' --max-time 5 "http://127.0.0.1:$host_port$path" || true)"
            if [ "$status" = "200" ]; then
                break
            fi
            if [ "$SECONDS" -ge "$deadline" ]; then
                echo "GET $path did not answer 200 within ${wait_seconds}s (last status: ${status:-none})" >&2
                return 1
            fi
            sleep 2
        done
    done
}

wait_for_pbx() {
    local deadline=$((SECONDS + wait_seconds))
    until [ "$(pbx_state)" = "running healthy" ]; do
        if [ "$SECONDS" -ge "$deadline" ]; then
            echo "asterisk did not become healthy within ${wait_seconds}s" >&2
            return 1
        fi
        sleep 2
    done
}

cmd_up() {
    local cert_output recreate=()
    mkdir -p "$state_dir"
    server_env
    compose down --volumes --timeout 10 >/dev/null 2>&1 || true
    make_secrets
    if ! podman network exists "$network"; then
        remember e2e-network
    fi
    if ! podman container exists "$asterisk"; then
        remember e2e-asterisk
    fi
    cert_output="$("$interop/certs/gen.sh")"
    echo "$cert_output"
    case "$cert_output" in
        *written*) recreate=(--force-recreate) ;;
    esac
    lab_compose up -d ${recreate[@]+"${recreate[@]}"} asterisk
    wait_for_pbx
    podman build -t "$far_end_image" -f "$interop/baresip/Containerfile" "$interop/baresip"
    podman build -t "$sipp_image" -f "$interop/sipp/Containerfile" "$interop/sipp"
    podman build -t "$builder_image" -f "$fixtures/Containerfile.builder" "$fixtures"
    if [ "$HAIL_IMAGE" = "$default_server_image" ]; then
        podman build --format docker --file "$repo/deploy/Containerfile.server" --tag "$default_server_image" "$repo"
    fi
    compose up --detach postgres
    compose run --rm -T admin-init
    compose up --detach server
    wait_for_server
    echo "the stack is up: server on 127.0.0.1:$host_port, public URL $issuer"
}

build_cli() {
    podman run --rm \
        -v "$repo:/src:ro" \
        -v "$target_volume:/target" \
        -v "$registry_volume:/usr/local/cargo/registry" \
        -e RUSTUP_TOOLCHAIN="$toolchain" \
        -e CARGO_TARGET_DIR=/target \
        -e CARGO_INCREMENTAL=0 \
        -e CARGO_PROFILE_DEV_DEBUG=0 \
        -w /src \
        "$builder_image" \
        cargo build -p hail-cli --locked --message-format=json \
        | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1
}

require_stack() {
    local server
    server="$(service_container server)"
    if [ -z "$server" ] || [ "$(podman inspect --format '{{.State.Status}}' "$server")" != "running" ]; then
        echo "the server is not running; run 'e2e-tests.sh up' first" >&2
        return 2
    fi
    if [ "$(pbx_state)" != "running healthy" ]; then
        echo "asterisk is not up; run 'e2e-tests.sh up' first" >&2
        return 2
    fi
    if [ ! -r "$secrets_dir/user_password" ]; then
        echo "the generated secrets are missing; run 'e2e-tests.sh up' first" >&2
        return 2
    fi
}

cmd_run() {
    local executable server_container status=0
    require_stack || return
    executable="$(build_cli)" || return
    if [ -z "$executable" ]; then
        echo "building hail-cli produced no executable" >&2
        return 1
    fi
    rm -rf "$report_dir"
    mkdir -p "$report_dir"
    export HAIL_E2E_PORT="$host_port"
    export HAIL_E2E_ISSUER="$issuer"
    server_container="$(service_container server)"
    export HAIL_E2E_SERVER_CONTAINER="$server_container"
    export HAIL_E2E_PBX_CONTAINER="$asterisk"
    export HAIL_E2E_NETWORK="$network"
    export HAIL_E2E_CLI_VOLUME="$target_volume"
    export HAIL_E2E_CLI_PATH="$executable"
    export HAIL_E2E_IMAGE="$far_end_image"
    export HAIL_E2E_SIPP_IMAGE="$sipp_image"
    export HAIL_E2E_CA="$interop/.generated/ca.pem"
    export HAIL_E2E_SCENARIOS="$interop/sipp"
    export HAIL_E2E_SECRETS_DIR="$secrets_dir"
    export HAIL_E2E_REPORT_DIR="$report_dir"
    export HAIL_E2E_ADMIN_EMAIL="$admin_email"
    export HAIL_E2E_WAIT_SECONDS="$step_wait_seconds"
    export CARGO_INCREMENTAL=0
    cargo test -p hail-cli --test e2e --locked --no-run || return
    cargo test -p hail-cli --test e2e --locked -- --ignored --nocapture --test-threads=1 \
        2>&1 | tee "$report_dir/test.log" || status=$?
    scrub_check || status=1
    if [ -f "$report_dir/report.md" ]; then
        cat "$report_dir/report.md"
        if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
            {
                printf '## End-to-end slice\n\n'
                cat "$report_dir/report.md"
            } >>"$GITHUB_STEP_SUMMARY"
        fi
    else
        echo "the test wrote no report" >&2
        status=1
    fi
    return "$status"
}

scrub_check() {
    local patterns file value found count=0 status
    patterns="$secrets_dir/.patterns"
    if [ ! -d "$secrets_dir" ]; then
        echo "scrub check: the secrets directory $secrets_dir is missing, the report cannot be checked" >&2
        return 1
    fi
    (
        umask 077
        : >"$patterns"
    )
    for file in "$secrets_dir"/*; do
        if [ ! -f "$file" ]; then
            continue
        fi
        value="$(tr -d '\r\n' <"$file")"
        if [ -z "$value" ]; then
            rm -f "$patterns"
            echo "scrub check: the secret file $file is empty or unreadable" >&2
            return 1
        fi
        printf '%s\n' "$value" >>"$patterns"
        count=$((count + 1))
    done
    if [ "$count" -eq 0 ]; then
        rm -f "$patterns"
        echo "scrub check: $secrets_dir holds no secret files, the report cannot be checked" >&2
        return 1
    fi
    if found="$(grep -rlFf "$patterns" "$report_dir")"; then
        status=0
    else
        status=$?
    fi
    rm -f "$patterns"
    if [ "$status" -gt 1 ]; then
        echo "scrub check: grep failed on $report_dir (status $status)" >&2
        return 1
    fi
    if [ -n "$found" ]; then
        printf '%s\n' "$found" | while read -r file; do
            rm -rf "$file"
            echo "removed $file: it held a generated secret" >&2
        done
        return 1
    fi
}

cmd_logs() {
    local server
    logs_written=1
    mkdir -p "$report_dir/lab-logs"
    server="$(service_container server)"
    if [ -n "$server" ]; then
        podman logs "$server" >"$report_dir/lab-logs/server.log" 2>&1 || true
    fi
    podman logs "$asterisk" 2>&1 \
        | sed -E 's/(inline:)[A-Za-z0-9+\/=]+/\1REDACTED/g' >"$report_dir/lab-logs/asterisk.log" || true
    scrub_check
}

sweep_suite_containers() {
    local id
    for id in $(podman ps -aq --filter "name=hail-e2e-" 2>/dev/null); do
        podman rm -f --time 1 "$id" >/dev/null 2>&1 || true
    done
}

cmd_down() {
    local attached status=0
    server_env
    sweep_suite_containers
    compose down --volumes --timeout 10 >/dev/null 2>&1 || status=1
    if grep -qx e2e-asterisk "$owned_file" 2>/dev/null; then
        if ! podman rm -f --time 5 "$asterisk" >/dev/null; then
            echo "warning: podman could not remove $asterisk" >&2
            if podman container exists "$asterisk"; then
                status=1
            fi
        fi
    fi
    if grep -qx e2e-network "$owned_file" 2>/dev/null && podman network exists "$network"; then
        attached="$(podman ps -a --filter "network=$network" --format '{{.Names}}')"
        if [ -n "$attached" ]; then
            echo "leaving $network in place; still used by: $attached" >&2
        else
            if ! podman network rm "$network" >/dev/null; then
                echo "warning: podman could not remove network $network" >&2
                if podman network exists "$network"; then
                    status=1
                fi
            fi
        fi
    fi
    rm -f "$owned_file"
    chmod -R u+w "$secrets_dir" 2>/dev/null || true
    rm -rf "$secrets_dir"
    return "$status"
}

finish() {
    local status=$?
    trap - EXIT
    if [ "$status" -ne 0 ]; then
        if [ "$logs_written" -eq 0 ]; then
            cmd_logs || status=1
        fi
        if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
            printf '\n## End-to-end run failed\n\ne2e-tests.sh exited with status %s. Logs: the e2e-logs artifact.\n' "$status" >>"$GITHUB_STEP_SUMMARY" || true
        fi
    fi
    if ! cmd_down; then
        echo "bringing the stack down failed" >&2
        if [ "$status" -eq 0 ]; then
            status=1
        fi
    fi
    release_lock
    exit "$status"
}

leave() {
    sweep_suite_containers || true
    release_lock
}

case "${1:-}" in
    up | run | logs | down)
        take_lock
        trap leave EXIT
        trap 'exit 130' INT
        trap 'exit 143' TERM
        command="$1"
        shift
        "cmd_$command" "$@"
        ;;
    "")
        take_lock
        trap finish EXIT
        trap 'exit 130' INT
        trap 'exit 143' TERM
        status=0
        cmd_up
        cmd_run || status=$?
        cmd_logs || status=1
        exit "$status"
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
