#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
interop="$repo/interop"
state="$interop/.ios-dev-lab"
asterisk="hail-interop-asterisk"
network="hail-interop_lab"
wait_seconds="${IOS_DEV_LAB_WAIT_SECONDS:-180}"
tmp_root="${TMPDIR:-/tmp}"
tmp_root="${tmp_root%/}"
export PODMAN_COMPOSE_WARNING_LOGS=false

. "$repo/scripts/lab-lock.sh"

usage() {
    cat <<'USAGE'
usage: ios-dev-lab.sh up|down|status

  up      start the lab Asterisk (TLS on 127.0.0.1:5061), build hail-server and run it in dev mode on a
          free loopback port with a throw-away database, seed the lab SIP server and account 1001 for
          the dev administrator, and print the server URL on the last line
  down    stop what 'up' started and remove the throw-away directory
  status  show whether the lab is up and where
USAGE
}

die() {
    echo "ios-dev-lab: $*" >&2
    exit 1
}

need() {
    local tool
    for tool in "$@"; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool is required"
    done
}

pbx_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' "$asterisk" 2>/dev/null || echo "missing -"
}

alive() {
    [ -n "$1" ] && kill -0 "$1" 2>/dev/null
}

server_running() {
    alive "$1" || return 1
    case "$(ps -p "$1" -o command= 2>/dev/null || true)" in
        "$repo/target/debug/hail-server serve"*) return 0 ;;
        *) return 1 ;;
    esac
}

owned_workdir() {
    case "$1" in
        "$tmp_root"/hail-ios-lab.*/* | *..*) return 1 ;;
        "$tmp_root"/hail-ios-lab.*) return 0 ;;
        *) return 1 ;;
    esac
}

read_state() {
    cat "$state/$1" 2>/dev/null || true
}

free_port() {
    python3 -I -c 'import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()'
}

start_asterisk() {
    local cert_output recreate=() deadline
    if ! podman network exists "$network"; then
        echo network >>"$state/owned"
    fi
    if ! podman container exists "$asterisk"; then
        echo asterisk >>"$state/owned"
    elif ! podman inspect --format '{{range .Mounts}}{{.Source}} {{end}}' "$asterisk" | grep -q "$interop/.generated/asterisk"; then
        die "$asterisk runs with certificates from another checkout; stop it there first"
    fi
    cert_output="$("$interop/certs/gen.sh")"
    echo "$cert_output"
    case "$cert_output" in
        *written*) recreate=(--force-recreate) ;;
    esac
    podman compose -f "$interop/compose.yaml" up -d ${recreate[@]+"${recreate[@]}"} asterisk
    deadline=$((SECONDS + wait_seconds))
    until [ "$(pbx_state)" = "running healthy" ]; do
        if [ "$SECONDS" -ge "$deadline" ]; then
            podman logs --tail 40 "$asterisk" >&2 || true
            die "asterisk did not become healthy within ${wait_seconds}s"
        fi
        sleep 2
    done
    echo "asterisk is up on 127.0.0.1:5061 (TLS)"
}

build_server() {
    echo "building hail-server (log: $state/build.log)"
    if ! (cd "$repo" && CARGO_INCREMENTAL=0 cargo build -p hail-server --locked) >"$state/build.log" 2>&1; then
        tail -n 30 "$state/build.log" >&2
        die "building hail-server failed"
    fi
}

start_database() {
    local work="$1"
    LC_ALL=C initdb --pgdata "$work/pg" --username hail --auth trust --encoding UTF8 --no-locale --no-instructions \
        >"$work/initdb.log" 2>&1 || {
        tail -n 20 "$work/initdb.log" >&2
        die "initdb failed"
    }
    LC_ALL=C pg_ctl --pgdata "$work/pg" --log "$work/postgres.log" --wait \
        --options "-c listen_addresses='' -k $work" start >/dev/null || {
        tail -n 20 "$work/postgres.log" >&2
        die "postgres did not start"
    }
    printf 'postgres:///postgres?host=%s&user=hail\n' "$work" >"$work/database-url"
}

start_server() {
    local work="$1" port="$2" server="$repo/target/debug/hail-server" url deadline pid
    url="http://127.0.0.1:$port"
    env -i PATH="$PATH" HOME="$HOME" "$server" keys generate --out "$work/kek" >/dev/null
    env -i PATH="$PATH" HOME="$HOME" \
        HAIL_DEV_MODE=1 \
        HAIL_SERVER_LISTEN="127.0.0.1:$port" \
        HAIL_SERVER_PUBLIC_URL="$url" \
        HAIL_DATABASE_URL_FILE="$work/database-url" \
        HAIL_SECRETS_KEK_FILE="$work/kek" \
        nohup "$server" serve >"$work/server.log" 2>&1 &
    pid=$!
    echo "$pid" >"$state/server.pid"
    deadline=$((SECONDS + wait_seconds))
    until [ "$(curl --silent --output /dev/null --write-out '%{http_code}' --max-time 2 "$url/readyz" || true)" = "200" ]; do
        if ! alive "$pid"; then
            tail -n 30 "$work/server.log" >&2
            die "hail-server exited during start-up"
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            tail -n 30 "$work/server.log" >&2
            die "hail-server was not ready within ${wait_seconds}s"
        fi
        sleep 1
    done
    echo "hail-server is ready in dev mode (log: $work/server.log)"
}

seed() {
    python3 -I - "$1" <<'PY'
import html.parser
import json
import sys
import urllib.error
import urllib.parse
import urllib.request

PORT = int(sys.argv[1])
BASE = f"http://127.0.0.1:{PORT}"
ADMIN = "/api/v1/admin"
DEV_USER = "admin"
DEV_PASSWORD = "admin"
SIP_USER = "1001"
SIP_PASSWORD = "test-1001"


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


OPENER = urllib.request.build_opener(NoRedirect)


def send(method, path, headers=None, body=None):
    request = urllib.request.Request(BASE + path, data=body, method=method, headers=headers or {})
    try:
        with OPENER.open(request, timeout=30) as answer:
            return answer.status, answer.headers, answer.read()
    except urllib.error.HTTPError as answer:
        return answer.code, answer.headers, answer.read()


def fail(what, status):
    sys.exit(f"ios-dev-lab: {what} answered {status}")


def cookie(headers, name):
    for value in headers.get_all("Set-Cookie") or []:
        pair = value.split(";", 1)[0]
        if pair.startswith(name + "="):
            return pair
    sys.exit(f"ios-dev-lab: no {name} cookie was set")


def local(location):
    parts = urllib.parse.urlsplit(location)
    return parts.path + ("?" + parts.query if parts.query else "")


class Hidden(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self.fields = {}

    def handle_starttag(self, tag, attrs):
        values = dict(attrs)
        if tag == "input" and values.get("type") == "hidden" and values.get("name"):
            self.fields[values["name"]] = values.get("value") or ""


def hidden(page):
    parser = Hidden()
    parser.feed(page.decode("utf-8", "replace"))
    return parser.fields


status, headers, _ = send("GET", "/console/sign-in")
if status != 303:
    fail("GET /console/sign-in", status)
pending = cookie(headers, "__Host-hail-console-sign-in")
status, _, page = send("GET", local(headers["Location"]))
if status != 200:
    fail("the hosted sign-in page", status)
form = {key: hidden(page)[key] for key in ("client_id", "auth_session", "csrf_token")}
form.update(username=DEV_USER, password=DEV_PASSWORD)
browser = {"Origin": BASE, "Sec-Fetch-Site": "same-origin"}
status, headers, _ = send(
    "POST", "/oauth/authorize",
    {"Content-Type": "application/x-www-form-urlencoded", **browser},
    urllib.parse.urlencode(form).encode(),
)
if status != 303:
    fail("the dev administrator sign-in", status)
status, headers, _ = send("GET", local(headers["Location"]), {"Cookie": pending})
if status != 303:
    fail("the console callback", status)
session = cookie(headers, "__Host-hail-console")
status, _, body = send("GET", ADMIN + "/session", {"Cookie": session})
if status != 200:
    fail("GET /session", status)
csrf = json.loads(body)["csrf_token"]


def call(method, path, expect, payload=None, etag=None):
    headers = {"Cookie": session, "X-CSRF-Token": csrf, "Accept": "application/json", **browser}
    if etag:
        headers["If-Match"] = etag
    data = None
    if payload is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(payload).encode()
    status, answer_headers, body = send(method, ADMIN + path, headers, data)
    if status != expect:
        fail(f"{method} {path}", status)
    document = json.loads(body) if body else {}
    return document, answer_headers.get("ETag") or document.get("etag")


methods, _ = call("GET", "/auth-methods", 200)
password_method = next(item for item in methods["items"] if item["id"] == "local")
if not password_method.get("enabled"):
    call("PATCH", "/auth-methods/local", 200, {"enabled": True}, password_method["etag"])

users, _ = call("GET", "/users?q=" + DEV_USER, 200)
user_id = next(item["id"] for item in users["items"] if item["email"] == DEV_USER)

server, _ = call("POST", "/sip-servers", 201, {
    "label": "Lab Asterisk",
    "domain": "localhost",
    "port": 5061,
    "registrar": None,
    "outbound_proxy": None,
    "register": True,
    "register_expires": 300,
    "transport": "tls",
    "srtp": "off",
    "allow_self_signed": False,
    "ca_pins": [],
    "rport": True,
    "keepalive": None,
    "nat": {"mode": "none", "urls": []},
    "dtmf": "rfc2833",
    "voicemail_number": None,
    "credential_mode": "static",
})
account, account_etag = call("POST", "/sip-accounts", 201, {
    "sip_server_id": server["id"],
    "user": SIP_USER,
    "auth_user": SIP_USER,
    "display_name": "Lab 1001",
    "call_display": None,
    "credential_mode": "static",
    "password": SIP_PASSWORD,
})
call(
    "POST", f"/sip-accounts/{account['id']}/assignments", 201,
    {"assignee": {"type": "user", "id": user_id}}, account_etag,
)
print("seeded: SIP server localhost:5061 (TLS), account 1001 assigned to the dev administrator")
PY
}

stop_everything() {
    local status=0 pid work attached
    pid="$(read_state server.pid)"
    if server_running "$pid"; then
        kill -TERM "$pid" 2>/dev/null || true
        for _ in $(seq 1 45); do
            server_running "$pid" || break
            sleep 1
        done
        if server_running "$pid"; then
            kill -KILL "$pid" 2>/dev/null || true
        fi
    elif alive "$pid"; then
        echo "warning: pid $pid is no longer hail-server; not signalling it" >&2
    fi
    work="$(read_state workdir)"
    if [ -n "$work" ] && ! owned_workdir "$work"; then
        echo "warning: not touching unexpected directory $work" >&2
        work=""
    fi
    if [ -n "$work" ] && [ -d "$work/pg" ]; then
        pg_ctl --pgdata "$work/pg" --mode fast --wait stop >/dev/null 2>&1 || true
    fi
    if grep -qx asterisk "$state/owned" 2>/dev/null && podman container exists "$asterisk"; then
        if ! podman rm -f --time 5 "$asterisk" >/dev/null; then
            echo "warning: podman could not remove $asterisk" >&2
            status=1
        fi
    fi
    if grep -qx network "$state/owned" 2>/dev/null && podman network exists "$network"; then
        attached="$(podman ps -a --filter "network=$network" --format '{{.Names}}')"
        if [ -n "$attached" ]; then
            echo "leaving $network in place; still used by: $attached" >&2
        elif ! podman network rm "$network" >/dev/null; then
            echo "warning: podman could not remove network $network" >&2
            status=1
        fi
    fi
    if [ -n "$work" ]; then
        rm -rf "$work"
    fi
    if [ "$status" -eq 0 ]; then
        rm -rf "$state"
    else
        echo "warning: keeping $state; run 'ios-dev-lab.sh down' again" >&2
    fi
    return "$status"
}

cmd_up() {
    local work port socket
    need podman cargo curl python3 initdb pg_ctl
    if [ -e "$state" ]; then
        die "the lab is already up or was left half-way (state in $state); run 'ios-dev-lab.sh down' first"
    fi
    socket="$tmp_root/hail-ios-lab.XXXXXX/.s.PGSQL.5432"
    if [ "${#socket}" -gt 103 ]; then
        die "the PostgreSQL socket path under TMPDIR would be ${#socket} bytes (macOS allows 103); run with a shorter TMPDIR, for example TMPDIR=/tmp"
    fi
    mkdir -p "$state"
    trap 'status=$?; if [ "$status" -ne 0 ]; then echo "ios-dev-lab: up failed; cleaning up" >&2; stop_everything || true; fi; release_lock' EXIT
    work="$(mktemp -d "$tmp_root/hail-ios-lab.XXXXXX")"
    chmod 700 "$work"
    echo "$work" >"$state/workdir"
    start_asterisk
    build_server
    start_database "$work"
    port="$(free_port)"
    echo "$port" >"$state/port"
    start_server "$work" "$port"
    seed "$port"
    echo "http://127.0.0.1:$port"
}

cmd_down() {
    if [ ! -e "$state" ]; then
        echo "the lab is not up"
        return 0
    fi
    stop_everything
    echo "the lab is down"
}

cmd_status() {
    local pid port
    pid="$(read_state server.pid)"
    port="$(read_state port)"
    echo "asterisk: $(pbx_state)"
    if server_running "$pid"; then
        echo "hail-server: running (pid $pid)"
        echo "http://127.0.0.1:$port"
    elif [ -e "$state" ]; then
        echo "hail-server: not running; state is left in $state, run 'ios-dev-lab.sh down'"
        return 1
    else
        echo "hail-server: not running"
        return 1
    fi
}

case "${1:-}" in
    up | down)
        take_lock
        trap release_lock EXIT
        "cmd_$1"
        ;;
    status) cmd_status ;;
    *)
        usage >&2
        exit 2
        ;;
esac
