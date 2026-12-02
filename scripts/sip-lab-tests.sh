#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
interop="$repo/interop"
fixtures="$repo/crates/hail-sip/tests/fixtures"
builder_image="localhost/hail-sip-lab-builder:local"
runner_image="localhost/hail-interop-sipp:local"
target_volume="hail-sip-lab-target"
registry_volume="hail-sip-lab-registry"
network="hail-interop_lab"
wait_seconds="${SIP_LAB_WAIT_SECONDS:-180}"
export PODMAN_COMPOSE_WARNING_LOGS=false

compose() {
    podman compose -f "$interop/compose.yaml" "$@"
}

usage() {
    cat <<'USAGE'
usage: sip-lab-tests.sh [up|run|down|clean]

  (none)  bring the lab up, run the hail-sip lab tests, always bring the lab down
  up      generate certificates, start Asterisk, build the SIPp and builder images
  run     build the lab tests for Linux and run them inside the lab network
  down    stop the lab and remove its volumes (interop/run.sh down)
  clean   remove the build cache volumes and the builder image
USAGE
}

asterisk_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' hail-interop-asterisk 2>/dev/null || echo "missing -"
}

wait_asterisk() {
    local deadline=$((SECONDS + wait_seconds)) state
    while :; do
        state="$(asterisk_state)"
        case "$state" in
            "running healthy") return 0 ;;
            "exited "* | "stopped "* | "missing "*)
                echo "asterisk is not running ($state)" >&2
                compose logs --tail 40 asterisk >&2 || true
                return 1
                ;;
        esac
        if [ "$SECONDS" -ge "$deadline" ]; then
            echo "timed out after ${wait_seconds}s waiting for asterisk" >&2
            compose logs --tail 40 asterisk >&2 || true
            return 1
        fi
        sleep 2
    done
}

cmd_up() {
    "$interop/certs/gen.sh"
    compose up -d asterisk
    wait_asterisk
    compose --profile tools build sipp
    podman build -t "$builder_image" -f "$fixtures/Containerfile.builder" "$fixtures"
}

cmd_run() {
    local executable
    if ! "$interop/certs/gen.sh" --check; then
        echo "certificates are missing or expired; run 'sip-lab-tests.sh up' first" >&2
        return 2
    fi
    if [ "$(asterisk_state)" != "running healthy" ]; then
        echo "asterisk is not up; run 'sip-lab-tests.sh up' first" >&2
        return 2
    fi
    executable="$(podman run --rm \
        -v "$repo:/src:ro" \
        -v "$target_volume:/target" \
        -v "$registry_volume:/usr/local/cargo/registry" \
        -e CARGO_TARGET_DIR=/target \
        -e CARGO_INCREMENTAL=0 \
        -e CARGO_PROFILE_DEV_DEBUG=0 \
        -w /src \
        "$builder_image" \
        cargo test -p hail-sip --test lab --locked --no-run --message-format=json \
        | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)"
    if [ -z "$executable" ]; then
        echo "building the lab tests produced no executable" >&2
        return 1
    fi
    podman run --rm \
        --name "hail-sip-lab-run-$$" \
        --network "$network" \
        -v "$target_volume:/target:ro" \
        -v "$interop/.generated/ca.pem:/certs/ca.pem:ro" \
        -v "$interop/sipp:/scenarios:ro" \
        -v "$fixtures:/fixtures:ro" \
        --entrypoint "$executable" \
        "$runner_image" \
        --ignored --test-threads=1
}

cmd_down() {
    "$interop/run.sh" down
}

cmd_clean() {
    podman volume rm -f "$target_volume" "$registry_volume"
    podman image rm -f "$builder_image"
}

finish() {
    local status=$?
    trap - EXIT
    if ! cmd_down; then
        echo "bringing the lab down failed" >&2
        if [ "$status" -eq 0 ]; then
            status=1
        fi
    fi
    exit "$status"
}

case "${1:-}" in
    up) cmd_up ;;
    run) cmd_run ;;
    down) cmd_down ;;
    clean) cmd_clean ;;
    "")
        trap finish EXIT
        trap 'exit 130' INT TERM
        cmd_up
        cmd_run
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
