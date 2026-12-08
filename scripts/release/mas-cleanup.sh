#!/usr/bin/env bash
set -euo pipefail

: "${RUNNER_TEMP:?}"
signing="$RUNNER_TEMP/hail-mas-signing"
upload="$RUNNER_TEMP/hail-mas-upload"
keychain="$signing/signing.keychain-db"
if [ -e "$keychain" ]; then
  security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2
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
