#!/usr/bin/env bash
set -euo pipefail

: "${RUNNER_TEMP:?}"
hosted=""
if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then
  hosted=1
fi
for dir in "$RUNNER_TEMP"/hail-ios-signing.* "$RUNNER_TEMP"/hail-ios-upload.*; do
  [ -e "$dir" ] || continue
  keychain="$dir/signing.keychain-db"
  if [ -e "$keychain" ] && [ -n "$hosted" ]; then
    security delete-keychain "$keychain" || echo "ios-cleanup: security could not delete $keychain" >&2
  elif [ -e "$keychain" ]; then
    HOME="$dir/home" security delete-keychain "$keychain" || echo "ios-cleanup: security could not delete $keychain" >&2
  fi
  rm -rf "$dir"
done
if security list-keychains -d user | grep -qF "/hail-ios-signing."; then
  echo "ios-cleanup: a signing keychain is in the search list" >&2
  exit 1
fi
for dir in "$RUNNER_TEMP"/hail-ios-signing.* "$RUNNER_TEMP"/hail-ios-upload.*; do
  if [ -e "$dir" ]; then
    echo "ios-cleanup: $dir is still there" >&2
    exit 1
  fi
done
echo "ios-cleanup: keychain, profile and API key removed"
