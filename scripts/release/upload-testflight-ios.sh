#!/usr/bin/env bash
set -euo pipefail

usage="usage: upload-testflight-ios.sh [--dry-run] <.ipa> <version> <build number> <log directory>"
mode=upload
if [ "${1:-}" = --dry-run ]; then
  mode=dry-run
  shift
fi
ipa="${1:?$usage}"
version="${2:?$usage}"
build="${3:?$usage}"
logs="${4:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${RUNNER_TEMP:?}" "${ASC_KEY_ID:?}" "${ASC_ISSUER_ID:?}" "${APPLE_APP_ID:?}" "${APPLE_BUNDLE_ID:?}"

python3 "$here/release_tool.py" check-upload
if [ "$(python3 "$here/release_tool.py" build-number "$build" 0)" != "$build" ]; then
  echo "upload-testflight-ios: the build number must be a positive whole number without leading zeros" >&2
  exit 1
fi
case "$ipa" in
  *.ipa) ;;
  *)
    echo "upload-testflight-ios: $ipa is not an .ipa" >&2
    exit 1
    ;;
esac
if [ ! -f "$ipa" ] || [ ! -d "$logs" ]; then
  echo "upload-testflight-ios: $ipa or $logs is missing" >&2
  exit 1
fi
dir="$(mktemp -d "$RUNNER_TEMP/hail-ios-upload.XXXXXX")"
trap 'rm -rf "$dir"' EXIT
chmod 700 "$dir"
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
    echo "upload-testflight-ios: altool $name failed with exit $status" >&2
  fi
  return "$status"
}

altool validate --validate-app -f "$ipa" -t ios
case "$mode" in
  dry-run)
    echo "upload-testflight-ios: dry run, $(basename "$ipa") validated and not uploaded"
    ;;
  upload)
    altool upload --upload-package "$ipa" -t ios --apple-id "$APPLE_APP_ID" --bundle-id "$APPLE_BUNDLE_ID" \
      --bundle-version "$build" --bundle-short-version-string "$version"
    echo "upload-testflight-ios: Hail $version ($build) for iOS uploaded to App Store Connect"
    ;;
esac
