#!/usr/bin/env bash
state_dir="${TMPDIR:-/tmp}/hail-sip-lab-$(id -u)"
lock_dir="$state_dir/lock"
owned_file="$state_dir/owned"

take_lock() {
    local holder
    mkdir -p "$state_dir"
    if ! mkdir "$lock_dir" 2>/dev/null; then
        holder="$(cat "$lock_dir/pid" 2>/dev/null || true)"
        if [ -n "$holder" ] && kill -0 "$holder" 2>/dev/null; then
            echo "lab is busy: another lab script is already running as pid $holder (lock $lock_dir)" >&2
            exit 3
        fi
        rm -rf "$lock_dir"
        if ! mkdir "$lock_dir" 2>/dev/null; then
            echo "lab is busy: another lab script took the lock $lock_dir" >&2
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

remember() {
    if ! grep -qx "$1" "$owned_file" 2>/dev/null; then
        echo "$1" >>"$owned_file"
    fi
}
