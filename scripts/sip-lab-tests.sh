#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
interop="$repo/interop"
fixtures="$repo/crates/hail-sip/tests/fixtures"
builder_image="localhost/hail-sip-lab-builder:local"
runner_image="localhost/hail-interop-sipp:local"
target_volume="${SIP_LAB_TARGET_VOLUME:-hail-sip-lab-target}"
registry_volume="${SIP_LAB_REGISTRY_VOLUME:-hail-sip-lab-registry}"
network="hail-interop_lab"
asterisk="hail-interop-asterisk"
far_end="hail-interop-baresip"
far_end_user="1003"
toolchain="1.99.1"
wait_seconds="${SIP_LAB_WAIT_SECONDS:-180}"
state_dir="${TMPDIR:-/tmp}/hail-sip-lab-$(id -u)"
lock_dir="$state_dir/lock"
owned_file="$state_dir/owned"
run_container="hail-sip-lab-run-$$"
export PODMAN_COMPOSE_WARNING_LOGS=false

compose() {
    podman compose -f "$interop/compose.yaml" "$@"
}

usage() {
    cat <<'USAGE'
usage: sip-lab-tests.sh [up|run|down|clean]

  (none)  bring the lab up, run the hail-sip lab tests, always bring the lab down
  up      generate certificates, start Asterisk and the baresip far end (user 1003),
          build the SIPp and builder images
  run     build the lab tests for Linux and run them inside the lab network;
          extra arguments go to the test binary (for example a test name filter)
  down    remove the container and network that 'up' created, nothing else
  clean   remove the build cache volumes and the builder image

SIP_LAB_TARGET_VOLUME and SIP_LAB_REGISTRY_VOLUME name other build cache volumes,
for example to build a modified copy of the tree without touching the shared cache.
USAGE
}

take_lock() {
    local holder
    mkdir -p "$state_dir"
    if ! mkdir "$lock_dir" 2>/dev/null; then
        holder="$(cat "$lock_dir/pid" 2>/dev/null || true)"
        if [ -n "$holder" ] && kill -0 "$holder" 2>/dev/null; then
            echo "lab is busy: sip-lab-tests.sh is already running as pid $holder (lock $lock_dir)" >&2
            exit 3
        fi
        rm -rf "$lock_dir"
        if ! mkdir "$lock_dir" 2>/dev/null; then
            echo "lab is busy: another sip-lab-tests.sh took the lock $lock_dir" >&2
            exit 3
        fi
    fi
    echo "$$" >"$lock_dir/pid"
}

release_lock() {
    if [ "$(cat "$lock_dir/pid" 2>/dev/null || true)" = "$$" ]; then
        rm -rf "$lock_dir"
    fi
}

remove_run_container() {
    if podman container exists "$run_container"; then
        podman rm -f "$run_container" >/dev/null
    fi
}

leave() {
    remove_run_container || echo "could not remove $run_container" >&2
    release_lock
}

asterisk_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' "$asterisk" 2>/dev/null || echo "missing -"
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

far_end_state() {
    podman inspect --format '{{.State.Status}}' "$far_end" 2>/dev/null || echo "missing"
}

wait_far_end() {
    local deadline=$((SECONDS + wait_seconds))
    while :; do
        if [ "$(far_end_state)" != "running" ]; then
            echo "the baresip far end is not running ($(far_end_state))" >&2
            compose --profile baresip logs --tail 40 baresip >&2 || true
            return 1
        fi
        if podman exec "$asterisk" asterisk -rx "pjsip show contacts" 2>/dev/null | grep -q "Contact: *$far_end_user/"; then
            return 0
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            echo "timed out after ${wait_seconds}s waiting for $far_end_user to register" >&2
            compose --profile baresip logs --tail 40 baresip >&2 || true
            return 1
        fi
        sleep 2
    done
}

remember() {
    if ! grep -qx "$1" "$owned_file" 2>/dev/null; then
        echo "$1" >>"$owned_file"
    fi
}

cmd_up() {
    mkdir -p "$state_dir"
    if ! podman network exists "$network"; then
        remember network
    fi
    if ! podman container exists "$asterisk"; then
        remember asterisk
    fi
    if ! podman container exists "$far_end"; then
        remember baresip
    fi
    "$interop/certs/gen.sh"
    compose up -d asterisk
    wait_asterisk
    compose --profile baresip up -d baresip
    wait_far_end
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
    if [ "$(far_end_state)" != "running" ]; then
        echo "the baresip far end is not up; run 'sip-lab-tests.sh up' first" >&2
        return 2
    fi
    executable="$(podman run --rm \
        -v "$repo:/src:ro" \
        -v "$target_volume:/target" \
        -v "$registry_volume:/usr/local/cargo/registry" \
        -e RUSTUP_TOOLCHAIN="$toolchain" \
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
        --name "$run_container" \
        --network "$network" \
        -v "$target_volume:/target:ro" \
        -v "$interop/.generated/ca.pem:/certs/ca.pem:ro" \
        -v "$interop/sipp:/scenarios:ro" \
        -v "$fixtures:/fixtures:ro" \
        --entrypoint "$executable" \
        "$runner_image" \
        --ignored --test-threads=1 "$@" &
    wait "$!"
}

cmd_down() {
    local attached
    if grep -qx baresip "$owned_file" 2>/dev/null; then
        compose --profile baresip rm -s -f baresip
    fi
    if grep -qx asterisk "$owned_file" 2>/dev/null; then
        compose rm -s -f asterisk
    fi
    if grep -qx network "$owned_file" 2>/dev/null && podman network exists "$network"; then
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
    podman image rm -f "$builder_image"
}

finish() {
    local status=$?
    trap - EXIT
    if ! remove_run_container; then
        echo "could not remove $run_container" >&2
        if [ "$status" -eq 0 ]; then
            status=1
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

case "${1:-}" in
    up | run | down | clean)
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
        cmd_up
        cmd_run
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
