#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
interop="$repo/interop"
fixtures="$repo/crates/hail-sip/tests/fixtures"
builder_image="localhost/hail-sip-lab-builder:local"
far_end_image="localhost/hail-interop-farend:local"
target_volume="${SIP_LAB_TARGET_VOLUME:-hail-sip-lab-target}"
registry_volume="${SIP_LAB_REGISTRY_VOLUME:-hail-sip-lab-registry}"
network="hail-interop_lab"
toolchain="1.99.1"
pbxs=(asterisk freeswitch kamailio)
report_dir="${INTEROP_REPORT_DIR:-$interop/.generated/report}"
export PODMAN_COMPOSE_WARNING_LOGS=false

. "$repo/scripts/lab-lock.sh"
owned_file="$state_dir/owned-interop"
logs_written=0

usage() {
    cat <<'USAGE'
usage: interop-tests.sh [up|run|logs|down|clean]

  (none)  bring the lab up, run the interop suite, always bring the lab down
  up      generate certificates, start Asterisk, FreeSWITCH and Kamailio, build the
          far end image and the Linux build image
  run     build hail-cli for Linux, run the suite on this host against the running
          lab and write the report; extra arguments go to the test binary (for
          example asterisk::register); exits 1 when any scenario fails
  logs    write the logs of the three PBXs to the report directory, with SRTP keys removed
  down    remove the containers and network that 'up' created, nothing else
  clean   remove the build cache volumes and the images of the suite

The report goes to interop/.generated/report (INTEROP_REPORT_DIR): report.json,
report.md, records/ (one file per PBX and scenario) and artifacts/ (logs of failed
scenarios). HAIL_INTEROP_WAIT_SECONDS sets the wait of one step (default 30);
INTEROP_WAIT_SECONDS sets how long 'up' waits for the PBXs (default 420).
SIP_LAB_TARGET_VOLUME and SIP_LAB_REGISTRY_VOLUME name other build cache volumes.
USAGE
}

pbx_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' "hail-interop-$1" 2>/dev/null || echo "missing -"
}

require_lab() {
    local pbx
    if ! "$interop/certs/gen.sh" --check; then
        echo "certificates are missing or expired; run 'interop-tests.sh up' first" >&2
        return 2
    fi
    for pbx in "${pbxs[@]}"; do
        if [ "$(pbx_state "$pbx")" != "running healthy" ]; then
            echo "$pbx is not up; run 'interop-tests.sh up' first" >&2
            return 2
        fi
    done
    if podman container exists hail-interop-baresip; then
        echo "the compose baresip container is running and would answer for user 1003; remove it with 'sip-lab-tests.sh down' or 'interop/run.sh down'" >&2
        return 2
    fi
}

sweep_suite_containers() {
    local id
    for id in $(podman ps -aq --filter "name=hail-interop-t1-" 2>/dev/null); do
        podman rm -f --time 1 "$id" >/dev/null 2>&1 || true
    done
}

cmd_up() {
    local pbx
    mkdir -p "$state_dir"
    if ! podman network exists "$network"; then
        remember interop-network
    fi
    for pbx in "${pbxs[@]}"; do
        if ! podman container exists "hail-interop-$pbx"; then
            remember "interop-$pbx"
        fi
    done
    if podman container exists hail-interop-baresip; then
        echo "the compose baresip container exists and would answer for user 1003; remove it first" >&2
        return 2
    fi
    "$interop/run.sh" up
    podman build -t "$far_end_image" -f "$interop/baresip/Containerfile" "$interop/baresip"
    podman build -t "$builder_image" -f "$fixtures/Containerfile.builder" "$fixtures"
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

cmd_run() {
    local executable status=0 summary=() matrix=()
    require_lab || return
    executable="$(build_cli)" || return
    if [ "$#" -eq 0 ]; then
        matrix=(--require-matrix)
    fi
    if [ -z "$executable" ]; then
        echo "building hail-cli produced no executable" >&2
        return 1
    fi
    rm -rf "$report_dir/records" "$report_dir/artifacts" "$report_dir/expected.txt" "$report_dir/test.log"
    mkdir -p "$report_dir"
    sweep_suite_containers
    export HAIL_INTEROP_CLI_VOLUME="$target_volume"
    export HAIL_INTEROP_CLI_PATH="$executable"
    export HAIL_INTEROP_IMAGE="$far_end_image"
    export HAIL_INTEROP_NETWORK="$network"
    export HAIL_INTEROP_CA="$interop/.generated/ca.pem"
    export HAIL_INTEROP_REPORT_DIR="$report_dir"
    export CARGO_INCREMENTAL=0
    cargo test -p hail-cli --test interop --locked --no-run || return
    cargo test -p hail-cli --test interop --locked -- --ignored --list "$@" \
        | grep ': test$' >"$report_dir/expected.txt" || true
    cargo test -p hail-cli --test interop --locked -- --ignored --test-threads=1 "$@" \
        2>&1 | tee "$report_dir/test.log" || status=$?
    sweep_suite_containers
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        summary=(--summary "$GITHUB_STEP_SUMMARY")
    fi
    python3 "$repo/scripts/interop-report.py" \
        --records "$report_dir/records" \
        --expected "$report_dir/expected.txt" \
        --out "$report_dir" \
        ${matrix[@]+"${matrix[@]}"} \
        ${summary[@]+"${summary[@]}"} || status=$?
    return "$status"
}

cmd_logs() {
    local pbx
    logs_written=1
    mkdir -p "$report_dir/lab-logs"
    for pbx in "${pbxs[@]}"; do
        podman logs "hail-interop-$pbx" 2>&1 \
            | sed -E 's/(inline:)[A-Za-z0-9+\/=]+/\1REDACTED/g' >"$report_dir/lab-logs/$pbx.log" || true
    done
}

cmd_down() {
    local pbx attached
    sweep_suite_containers
    for pbx in "${pbxs[@]}"; do
        if grep -qx "interop-$pbx" "$owned_file" 2>/dev/null; then
            podman rm -f --time 5 "hail-interop-$pbx" >/dev/null
        fi
    done
    if grep -qx interop-network "$owned_file" 2>/dev/null && podman network exists "$network"; then
        attached="$(podman ps -a --filter "network=$network" --format '{{.Names}}')"
        if [ -n "$attached" ]; then
            echo "leaving $network in place; still used by: $attached" >&2
        else
            podman network rm "$network" >/dev/null
        fi
    fi
    rm -f "$owned_file"
}

cmd_clean() {
    podman volume rm -f "$target_volume" "$registry_volume"
    podman image rm -f "$builder_image" "$far_end_image"
}

finish() {
    local status=$?
    trap - EXIT
    if [ "$status" -ne 0 ]; then
        if [ "$logs_written" -eq 0 ]; then
            cmd_logs || true
        fi
        if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
            printf '\n## Interop run failed\n\ninterop-tests.sh exited with status %s. Lab logs: the interop-lab-logs artifact (when the lab got as far as starting containers).\n' "$status" >>"$GITHUB_STEP_SUMMARY" || true
        fi
    fi
    if ! cmd_down; then
        echo "bringing the lab down failed" >&2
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
    up | run | logs | down | clean)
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
        cmd_run "$@" || status=$?
        cmd_logs
        exit "$status"
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
