#!/usr/bin/env bash
set -euo pipefail

binary="${1:?usage: single-instance.sh <path to the hail-desktop binary>}"
socket="/tmp/dev_globalart_hail_si.sock"
logs="$(mktemp -d "${TMPDIR:-/tmp}/hail-single-instance.XXXXXX")"
first=""
second=""
launched=""

fail() {
  echo "single-instance: $*" >&2
  for log in "$logs"/*.log; do
    [ -f "$log" ] && sed "s|^|$(basename "$log"): |" "$log" >&2
  done
  exit 1
}

cleanup() {
  for pid in "$first" "$second"; do
    if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
      kill -KILL "$pid" 2>/dev/null || true
    fi
  done
  if [ -n "$launched" ]; then
    rm -f "$socket"
  fi
  rm -rf "$logs"
}
trap cleanup EXIT

wait_for_exit() {
  local pid="$1" tries="$2"
  for _ in $(seq 1 "$tries"); do
    kill -0 "$pid" 2>/dev/null || return 0
    sleep 0.1
  done
  return 1
}

if pgrep -x hail-desktop >/dev/null; then
  fail "another hail-desktop is already running"
fi
rm -f "$socket"

launched=1
"$binary" >"$logs/first.log" 2>&1 &
first=$!
for _ in $(seq 1 150); do
  [ -S "$socket" ] && break
  kill -0 "$first" 2>/dev/null || fail "the first instance exited early"
  sleep 0.1
done
[ -S "$socket" ] || fail "the first instance did not claim $socket"

"$binary" >"$logs/second.log" 2>&1 &
second=$!
wait_for_exit "$second" 100 || {
  kill -KILL "$second" 2>/dev/null || true
  fail "the second instance kept running"
}
set +e
wait "$second"
second_status=$?
set -e
second=""
[ "$second_status" -eq 0 ] || fail "the second instance exited with $second_status"
kill -0 "$first" 2>/dev/null || fail "the first instance exited after the second launch"
echo "single-instance: second launch exited with 0, first instance $first still running"

kill -TERM "$first"
wait_for_exit "$first" 150 || fail "the first instance ignored SIGTERM for 15 s"
set +e
wait "$first"
first_status=$?
set -e
first=""
[ "$first_status" -eq 0 ] || fail "the first instance exited with $first_status after SIGTERM"
if pgrep -x hail-desktop >/dev/null; then
  fail "hail-desktop processes are left behind: $(pgrep -x hail-desktop | tr '\n' ' ')"
fi
[ -e "$socket" ] && fail "the instance socket $socket was not removed"
echo "single-instance: SIGTERM shut the first instance down with 0, no processes left"
