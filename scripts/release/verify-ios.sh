#!/usr/bin/env bash
set -euo pipefail

usage="usage: verify-ios.sh <Hail.app or .ipa> <version> <build number>"
input="${1:?$usage}"
version="${2:?$usage}"
build="${3:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${APPLE_TEAM_ID:?}"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-verify-ios.XXXXXX")"
scratch="$work/scratch.keychain-db"

isolated() {
  HOME="$work/home" "$@"
}

cleanup() {
  if [ -e "$scratch" ]; then
    isolated security delete-keychain "$scratch" || echo "verify-ios: could not delete $scratch" >&2
  fi
  rm -rf "$work"
}

trap cleanup EXIT
mkdir -m 700 "$work/home"

case "$input" in
  *.ipa)
    python3 "$here/release_tool.py" ios-ipa "$input"
    ditto -x -k "$input" "$work/ipa"
    app="$work/ipa/Payload/Hail.app"
    ;;
  *.app)
    app="$input"
    ;;
  *)
    echo "verify-ios: expected Hail.app or an .ipa, not $input" >&2
    exit 1
    ;;
esac
main="$app/Hail"
if [ ! -f "$main" ] || [ ! -f "$app/Info.plist" ]; then
  echo "verify-ios: $app has no Info.plist or no Hail executable" >&2
  exit 1
fi

codesign --verify --deep --strict --verbose=2 "$app"
codesign -d --entitlements - --xml "$app" > "$work/signed.plist" 2>/dev/null
codesign -d --verbose=2 "$app" 2> "$work/details.txt"
codesign -d --extract-certificates="$work/certificate" "$app" 2>/dev/null
if [ -f "$app/embedded.mobileprovision" ]; then
  isolated security create-keychain -p "" "$scratch"
  isolated security cms -D -k "$scratch" -i "$app/embedded.mobileprovision" -o "$work/profile.plist"
fi
if [ -f "$app/Assets.car" ]; then
  assetutil --info "$app/Assets.car" > "$work/assets.json"
fi
lipo -archs "$main" > "$work/archs.txt"
nm -u -arch arm64 "$main" > "$work/undefined.txt"
python3 "$here/release_tool.py" ios-verify "$work" "$app" --team-id "$APPLE_TEAM_ID" --version "$version" --build "$build"
echo "verify-ios: $(basename "$input") holds Hail $version ($build) for iOS, signed for team $APPLE_TEAM_ID"
