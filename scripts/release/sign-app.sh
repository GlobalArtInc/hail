#!/usr/bin/env bash
set -euo pipefail

mode="${1:?usage: sign-app.sh <dry-run|release> <Hail.app>}"
app="${2:?usage: sign-app.sh <dry-run|release> <Hail.app>}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-sign.XXXXXX")"
trap 'rm -rf "$work"' EXIT

executables="$(find "$app/Contents" -type f -perm -u+x)"
if [ "$executables" != "$app/Contents/MacOS/hail-desktop" ] || [ -e "$app/Contents/Frameworks" ]; then
  echo "sign-app: expected one executable and no frameworks in $app" >&2
  exit 1
fi

case "$mode" in
  dry-run)
    python3 "$here/release_tool.py" entitlements dry-run "$work/entitlements.plist"
    codesign --force --options runtime --entitlements "$work/entitlements.plist" --sign - "$app"
    ;;
  release)
    python3 "$here/release_tool.py" refuse-preview "$app"
    : "${HAIL_KEYCHAIN:?}" "${HAIL_TEAM_ID:?}" "${HAIL_APP_IDENTITY:?}" "${HAIL_PROFILE:?}"
    python3 "$here/release_tool.py" entitlements release "$work/entitlements.plist" --team-id "$HAIL_TEAM_ID"
    cp "$HAIL_PROFILE" "$app/Contents/embedded.provisionprofile"
    codesign --force --options runtime --timestamp --entitlements "$work/entitlements.plist" \
      --keychain "$HAIL_KEYCHAIN" --sign "$HAIL_APP_IDENTITY" "$app"
    ;;
  *)
    echo "sign-app: unknown mode $mode" >&2
    exit 1
    ;;
esac

codesign --verify --deep --strict --verbose=2 "$app"
codesign -d --entitlements - --xml "$app" > "$work/signed.plist" 2>/dev/null
python3 "$here/release_tool.py" same-plist "$work/entitlements.plist" "$work/signed.plist"
codesign -d --verbose=2 "$app" 2> "$work/details.txt"
if ! grep -Eq '^CodeDirectory .*flags=0x[0-9a-f]+\([a-z,-]*runtime' "$work/details.txt"; then
  echo "sign-app: the hardened runtime is not enabled" >&2
  exit 1
fi
if [ "$mode" = dry-run ]; then
  if ! grep -q '^Signature=adhoc$' "$work/details.txt" || [ -e "$app/Contents/embedded.provisionprofile" ]; then
    echo "sign-app: a dry run must be ad-hoc and carry no profile" >&2
    exit 1
  fi
elif ! grep -q "^TeamIdentifier=$HAIL_TEAM_ID\$" "$work/details.txt" \
  || ! grep -q '^Authority=Developer ID Application: ' "$work/details.txt" \
  || ! cmp -s "$HAIL_PROFILE" "$app/Contents/embedded.provisionprofile"; then
  echo "sign-app: the release signature lacks the Developer ID, the team or the profile" >&2
  exit 1
fi
echo "sign-app: signed $app ($mode)"
