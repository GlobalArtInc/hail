#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PODMAN_COMPOSE_WARNING_LOGS=false

pbxs=(asterisk freeswitch kamailio)
wait_seconds="${INTEROP_WAIT_SECONDS:-420}"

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
    "$here/certs/gen.sh"
    compose up -d "${pbxs[@]}"
    wait_ready
    echo "lab is up"
    cmd_status
}

cmd_down() {
    compose --profile '*' down --volumes --remove-orphans
}

cmd_status() {
    local pbx
    printf '%-12s %-10s %s\n' PBX STATE HEALTH
    for pbx in "${pbxs[@]}" baresip; do
        read -r state health < <(container_state "$pbx")
        printf '%-12s %-10s %s\n' "$pbx" "$state" "$health"
    done
}

sipp_run() {
    compose --profile tools run --rm -T sipp "$@"
}

cmd_register_test() {
    local pbx host port tls_result reg_result failed=0 logdir
    logdir="$(mktemp -d)"
    trap 'rm -rf "$logdir"' RETURN
    "$here/certs/gen.sh" >/dev/null
    for pbx in "${pbxs[@]}"; do
        if [ "$(container_state "$pbx")" != "running healthy" ]; then
            echo "$pbx is not up; run 'run.sh up' first" >&2
            return 2
        fi
    done
    compose --profile tools build sipp >/dev/null

    local rows=()
    for pbx in "${pbxs[@]}"; do
        host="$pbx.lab"
        port="$(tls_port "$pbx")"
        tls_result=ok
        reg_result=ok
        if ! compose --profile tools run --rm -T --entrypoint openssl sipp s_client \
            -connect "$host:$port" -servername "$host" -CAfile /certs/ca.pem \
            -verify_hostname "$host" -verify_return_error </dev/null >"$logdir/tls.log" 2>&1; then
            tls_result=FAIL
            failed=1
        fi
        if ! sipp_run "$host:$port" -sf /scenarios/register.xml -inf /scenarios/users.csv \
            -key domain "$host" -t l1 -tls_ca /certs/ca.pem \
            -tls_cert /certs/client/cert.pem -tls_key /certs/client/key.pem \
            -m 1 -timeout 20s -nostdin -trace_err >"$logdir/sipp.log" 2>&1; then
            reg_result=FAIL
            failed=1
        fi
        rows+=("$(printf '%-12s %-9s %-9s' "$pbx" "$tls_result" "$reg_result")")
        if [ "$tls_result" = FAIL ]; then
            echo "--- $pbx TLS check output" >&2
            tail -n 15 "$logdir/tls.log" >&2
        fi
        if [ "$reg_result" = FAIL ]; then
            echo "--- $pbx SIPp output" >&2
            tail -n 25 "$logdir/sipp.log" >&2
        fi
    done

    printf '%-12s %-9s %-9s\n' PBX TLS-CERT REGISTER
    printf '%s\n' "${rows[@]}"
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
    logs)
        shift
        cmd_logs "$@"
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
