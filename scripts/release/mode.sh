#!/usr/bin/env bash
set -euo pipefail

: "${GITHUB_OUTPUT:?}"
present=()
missing=()
for name in MACOS_CERTIFICATES_P12 MACOS_CERTIFICATES_P12_PASSWORD MACOS_PROVISIONING_PROFILE \
  NOTARY_API_KEY_P8 NOTARY_API_KEY_ID NOTARY_API_ISSUER_ID \
  TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD; do
  flag="HAS_$name"
  case "${!flag:-}" in
    true) present+=("$name") ;;
    false) missing+=("$name") ;;
    *)
      echo "::error::$flag must be true or false"
      exit 1
      ;;
  esac
done
if [ "${#missing[@]}" -eq 0 ]; then
  echo "mode=release" >> "$GITHUB_OUTPUT"
elif [ "${#present[@]}" -eq 0 ]; then
  echo "::warning::No signing secrets in the release environment: building an unsigned dry run, nothing is published. See docs/RELEASE.md."
  echo "mode=dry-run" >> "$GITHUB_OUTPUT"
else
  echo "::error::Some signing secrets are missing: ${missing[*]}. See docs/RELEASE.md."
  exit 1
fi
