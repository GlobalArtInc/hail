#!/usr/bin/env bash
set -euo pipefail

: "${RUNNER_TEMP:?}"
dir="$RUNNER_TEMP/hail-signing"
keychain="$dir/signing.keychain-db"
if [ -e "$keychain" ]; then
  security delete-keychain "$keychain"
fi
rm -rf "$dir"
if security list-keychains -d user | grep -qF "$keychain"; then
  echo "signing-cleanup: $keychain is still in the search list" >&2
  exit 1
fi
echo "signing-cleanup: signing material removed"
