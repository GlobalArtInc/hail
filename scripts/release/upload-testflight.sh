#!/usr/bin/env bash
set -euo pipefail

usage="usage: upload-testflight.sh [--dry-run] <.pkg> <version> <build number> <log directory>"
mode=upload
if [ "${1:-}" = --dry-run ]; then
  mode=dry-run
  shift
fi
pkg="${1:?$usage}"
version="${2:?$usage}"
build="${3:?$usage}"
logs="${4:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${RUNNER_TEMP:?}" "${ASC_KEY_ID:?}" "${ASC_ISSUER_ID:?}" "${APPLE_APP_ID:?}" "${APPLE_BUNDLE_ID:?}"
dir="$RUNNER_TEMP/hail-mas-upload"

python3 "$here/release_tool.py" check-upload
if [ "$(python3 "$here/release_tool.py" build-number "$build" 0)" != "$build" ]; then
  echo "upload-testflight: the build number must be a positive whole number without leading zeros" >&2
  exit 1
fi
if [ ! -f "$pkg" ] || [ ! -d "$logs" ]; then
  echo "upload-testflight: $pkg or $logs is missing" >&2
  exit 1
fi
if [ -e "$dir" ]; then
  echo "upload-testflight: $dir already exists" >&2
  exit 1
fi
mkdir -m 700 "$dir"
trap 'rm -rf "$dir"' EXIT
umask 077
python3 "$here/release_tool.py" decode-api-key "$dir/private_keys"

altool() {
  local name="$1" status=0
  shift
  (cd "$dir" && API_PRIVATE_KEYS_DIR="$dir/private_keys" xcrun altool "$@" --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID") \
    > "$dir/$name.raw" 2>&1 || status=$?
  python3 "$here/release_tool.py" scrub ASC_KEY_ID ASC_ISSUER_ID < "$dir/$name.raw" > "$logs/$name.log"
  cat "$logs/$name.log"
  if [ "$status" -ne 0 ]; then
    echo "upload-testflight: altool $name failed with exit $status" >&2
  fi
  return "$status"
}

altool validate --validate-app -f "$pkg" -t macos
case "$mode" in
  dry-run)
    echo "upload-testflight: dry run, $(basename "$pkg") validated and not uploaded"
    ;;
  upload)
    altool upload --upload-package "$pkg" -t macos --apple-id "$APPLE_APP_ID" --bundle-id "$APPLE_BUNDLE_ID" \
      --bundle-version "$build" --bundle-short-version-string "$version"
    echo "upload-testflight: Hail $version ($build) uploaded to App Store Connect"
    ;;
esac
