#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PODMAN_COMPOSE_WARNING_LOGS=false

pbxs=(asterisk freeswitch kamailio)
wait_seconds="${INTEROP_WAIT_SECONDS:-420}"
logdir=""

tls_port() {
    case "$1" in
        asterisk) echo 5061 ;;
        freeswitch) echo 5062 ;;
        kamailio) echo 5063 ;;
    esac
}

compose() {
    podman compose -f "$here/compose.yaml" "$@"
}

usage() {
    cat <<'USAGE'
usage: run.sh <command>

  up                  generate certificates, start Asterisk, FreeSWITCH and Kamailio, wait until ready
  down                stop everything (including optional profiles) and remove volumes
  status              show container state and health
  register-test       SIPp registers user 1001 over TLS on every PBX and prints a table
  relay-test          check that Kamailio refuses in-dialog requests routed to a foreign host
  logs <pbx> [args]   show logs of asterisk, freeswitch, kamailio or baresip (extra args go to compose logs)
USAGE
}

container_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' "hail-interop-$1" 2>/dev/null || echo "missing -"
}

wait_ready() {
    local deadline=$((SECONDS + wait_seconds)) pbx state pending
    while :; do
        pending=()
        for pbx in "${pbxs[@]}"; do
            state="$(container_state "$pbx")"
            case "$state" in
                "running healthy") ;;
                "exited "* | "stopped "* | "missing "*)
                    echo "$pbx is not running ($state)" >&2
                    compose logs --tail 40 "$pbx" >&2 || true
                    return 1
                    ;;
                *) pending+=("$pbx") ;;
            esac
        done
        if [ "${#pending[@]}" -eq 0 ]; then
            return 0
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            echo "timed out after ${wait_seconds}s waiting for: ${pending[*]}" >&2
            for pbx in "${pending[@]}"; do
                compose logs --tail 40 "$pbx" >&2 || true
            done
            return 1
        fi
        sleep 2
    done
}

cmd_up() {
    local cert_output recreate=()
    cert_output="$("$here/certs/gen.sh")"
    echo "$cert_output"
    case "$cert_output" in
        *written*) recreate=(--force-recreate) ;;
    esac
    compose up -d ${recreate[@]+"${recreate[@]}"} "${pbxs[@]}"
    wait_ready
    echo "lab is up"
    cmd_status
}

cmd_down() {
    compose --profile '*' down --volumes --remove-orphans
}

cmd_status() {
    local pbx state health
    printf '%-12s %-10s %s\n' PBX STATE HEALTH
    for pbx in "${pbxs[@]}" baresip; do
        read -r state health < <(container_state "$pbx")
        printf '%-12s %-10s %s\n' "$pbx" "$state" "$health"
    done
}

cleanup_test() {
    local id
    for id in $(podman ps -aq --filter "name=hail-interop-sipp-run-$$-" 2>/dev/null); do
        podman rm -f "$id" >/dev/null 2>&1 || true
    done
    if [ -n "$logdir" ]; then
        rm -rf "$logdir"
    fi
}

start_test() {
    local pbx
    "$here/certs/gen.sh" --check || {
        echo "certificates are missing or expired; run 'run.sh up' first" >&2
        return 2
    }
    for pbx in "${pbxs[@]}"; do
        if [ "$(container_state "$pbx")" != "running healthy" ]; then
            echo "$pbx is not up; run 'run.sh up' first" >&2
            return 2
        fi
    done
    logdir="$(mktemp -d)"
    trap 'cleanup_test; exit 130' INT TERM
    trap cleanup_test EXIT
    if ! compose --profile tools build sipp >"$logdir/build.log" 2>&1; then
        echo "building the sipp image failed:" >&2
        tail -n 30 "$logdir/build.log" >&2
        return 2
    fi
}

sipp_scenario() {
    local name="$1" host="$2" port="$3" scenario="$4"
    shift 4
    compose --profile tools run --rm -T --name "hail-interop-sipp-run-$$-$name" --entrypoint sh sipp \
        /scenarios/run-scenario.sh "$host:$port" -sf "/scenarios/$scenario" -inf /scenarios/users.csv -key domain "$host" \
        -t l1 -tls_ca /certs/ca.pem -tls_cert /certs/client/cert.pem -tls_key /certs/client/key.pem \
        -m 1 -timeout 20s -nostdin "$@"
}

print_reason() {
    local title="$1" file="$2"
    echo "--- $title" >&2
    if grep -q '^--- SIPp exit code' "$file"; then
        sed -n '/^--- SIPp exit code/,$p' "$file" >&2
    else
        tail -n 15 "$file" >&2
    fi
}

cmd_register_test() {
    local pbx host port tls_result reg_result failed=0
    start_test
    local rows=()
    for pbx in "${pbxs[@]}"; do
        host="$pbx.lab"
        port="$(tls_port "$pbx")"
        tls_result=ok
        reg_result=ok
        if ! compose --profile tools run --rm -T --name "hail-interop-sipp-run-$$-tls-$pbx" --entrypoint openssl sipp s_client \
            -connect "$host:$port" -servername "$host" -CAfile /certs/ca.pem \
            -verify_hostname "$host" -verify_return_error </dev/null >"$logdir/tls.log" 2>&1; then
            tls_result=FAIL
            failed=1
        fi
        if ! sipp_scenario "reg-$pbx" "$host" "$port" register.xml >"$logdir/sipp.log" 2>&1; then
            reg_result=FAIL
            failed=1
        fi
        rows+=("$(printf '%-12s %-9s %-9s' "$pbx" "$tls_result" "$reg_result")")
        if [ "$tls_result" = FAIL ]; then
            print_reason "$pbx TLS check" "$logdir/tls.log"
        fi
        if [ "$reg_result" = FAIL ]; then
            print_reason "$pbx REGISTER" "$logdir/sipp.log"
        fi
    done

    printf '%-12s %-9s %-9s\n' PBX TLS-CERT REGISTER
    printf '%s\n' "${rows[@]}"
    return "$failed"
}

cmd_relay_test() {
    local result=ok failed=0
    start_test
    if ! sipp_scenario relay kamailio.lab "$(tls_port kamailio)" relay.xml >"$logdir/sipp.log" 2>&1; then
        result=FAIL
        failed=1
        print_reason "kamailio relay" "$logdir/sipp.log"
    fi
    printf '%-12s %s\n' PBX "FOREIGN-ROUTE-REFUSED"
    printf '%-12s %s\n' kamailio "$result"
    return "$failed"
}

cmd_logs() {
    local pbx="${1:-}"
    case "$pbx" in
        asterisk | freeswitch | kamailio | baresip) ;;
        *)
            echo "usage: run.sh logs <asterisk|freeswitch|kamailio|baresip> [compose logs args]" >&2
            return 2
            ;;
    esac
    shift
    compose --profile baresip logs "$@" "$pbx"
}

case "${1:-}" in
    up) cmd_up ;;
    down) cmd_down ;;
    status) cmd_status ;;
    register-test) cmd_register_test ;;
    relay-test) cmd_relay_test ;;
    logs)
        shift
        cmd_logs "$@"
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
