#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 3 ]; then
    echo "usage: $0 BASE_URL USERNAME PASSWORD_FILE" >&2
    exit 2
fi
base="${1%/}"
username="$2"
password_file="$3"
current_password_file="$password_file"
client_header='Hail-Client: app="hail-cli", version="0.0.0", core="0.0.0", platform=linux'
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fail() {
    echo "smoke: $*" >&2
    exit 1
}

require_tool() {
    command -v "$1" >/dev/null || fail "$1 is required"
}

require_tool curl
require_tool jq
require_tool openssl

wait_for_discovery() {
    local attempt status
    for attempt in $(seq 1 90); do
        status="$(curl --silent --output "$work/discovery.json" --write-out '%{http_code}' --max-time 5 "$base/.well-known/hail" || true)"
        if [ "$status" = "200" ]; then
            return 0
        fi
        sleep 2
    done
    fail "GET /.well-known/hail did not answer 200 in time (last status: ${status:-none})"
}

post() {
    local path="$1"
    curl --silent --show-error --max-time 20 --header "$client_header" \
        --output "$work/reply.json" --write-out '%{http_code}' --config - "$base$path"
}

form() {
    local name value
    while [ "$#" -gt 1 ]; do
        name="$1"
        value="$2"
        shift 2
        value="${value//\\/\\\\}"
        value="${value//\"/\\\"}"
        printf 'data-urlencode = "%s=%s"\n' "$name" "$value"
    done
}

expect_json() {
    local filter="$1" what="$2"
    jq -e "$filter" "$work/reply.json" >/dev/null || fail "$what: unexpected answer, status $(jq -r '.status // .error // "none"' "$work/reply.json")"
}

sign_in_with_curl() {
    local password new_password verifier challenge session code status
    password="$(tr -d '\r\n' <"$password_file")"
    new_password="$(openssl rand -base64 18)"
    verifier="$(openssl rand -base64 48 | tr '+/' '-_' | tr -d '=\n')"
    challenge="$(printf '%s' "$verifier" | openssl dgst -sha256 -binary | openssl base64 -A | tr '+/' '-_' | tr -d '=')"

    status="$(form client_id hail-cli response_type code method local code_challenge "$challenge" code_challenge_method S256 | post /oauth/challenge)"
    [ "$status" = "200" ] || fail "first challenge request answered $status"
    expect_json '.status == "step" and .step == "credentials" and (.auth_session | length > 0)' "credentials step"
    session="$(jq -r '.auth_session' "$work/reply.json")"

    status="$(form client_id hail-cli response_type code method local auth_session "$session" username "$username" password "$password" | post /oauth/challenge)"
    [ "$status" = "200" ] || fail "credentials request answered $status"
    if jq -e '.status == "step" and .step == "change_password"' "$work/reply.json" >/dev/null; then
        status="$(form client_id hail-cli response_type code method local auth_session "$session" new_password "$new_password" confirm_password "$new_password" | post /oauth/challenge)"
        [ "$status" = "200" ] || fail "password change request answered $status"
        printf '%s\n' "$new_password" >"$work/new_password"
        current_password_file="$work/new_password"
    fi
    expect_json '.status == "code" and (.authorization_code | length > 0)' "sign-in code"
    code="$(jq -r '.authorization_code' "$work/reply.json")"

    status="$(form grant_type authorization_code client_id hail-cli code "$code" code_verifier "$verifier" | post /oauth/token)"
    [ "$status" = "200" ] || fail "token request answered $status"
    expect_json '(.access_token | length > 0) and (.refresh_token | length > 0)' "token response"
    echo "smoke: password sign-in of $username returned tokens"
}

wait_for_discovery
jq -e --arg issuer "$base" '.issuer == $issuer' "$work/discovery.json" >/dev/null || fail "discovery issuer is not $base"
echo "smoke: discovery answers 200"

sign_in_with_curl

if [ -n "${HAIL_SMOKE_EXTRA:-}" ]; then
    [ -x "$HAIL_SMOKE_EXTRA" ] || fail "HAIL_SMOKE_EXTRA is not an executable file"
    HAIL_SMOKE_PASSWORD_FILE="$current_password_file" "$HAIL_SMOKE_EXTRA" "$base" "$username"
fi
