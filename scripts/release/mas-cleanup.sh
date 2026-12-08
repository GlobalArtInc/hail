#!/usr/bin/env bash
set -euo pipefail

: "${RUNNER_TEMP:?}"
signing="$RUNNER_TEMP/hail-mas-signing"
upload="$RUNNER_TEMP/hail-mas-upload"
keychain="$signing/signing.keychain-db"
home="$signing/home"
if [ -e "$keychain" ]; then
  if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then
    security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2
  else
    HOME="$home" security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2
  fi
fi
rm -rf "$signing" "$upload"
if security list-keychains -d user | grep -qF "$keychain"; then
  echo "mas-cleanup: $keychain is still in the search list" >&2
  exit 1
fi
for path in "$signing" "$upload"; do
  if [ -e "$path" ]; then
    echo "mas-cleanup: $path is still there" >&2
    exit 1
  fi
done
echo "mas-cleanup: keychain, profile and API key removed"
