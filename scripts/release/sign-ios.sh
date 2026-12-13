#!/usr/bin/env bash
set -euo pipefail

usage="usage: sign-ios.sh <Hail.app> <output directory> <version>"
app="${1:?$usage}"
out="${2:?$usage}"
version="${3:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${RUNNER_TEMP:?}" "${APPLE_TEAM_ID:?}"
ipa="$out/Hail_${version}_ios.ipa"

if [ ! -f "$app/Info.plist" ] || [ ! -f "$app/Hail" ] || [ -e "$app/_CodeSignature" ] \
  || [ -e "$app/embedded.mobileprovision" ] || [ -e "$app/Frameworks" ] || [ -e "$app/PlugIns" ]; then
  echo "sign-ios: expected an unsigned $app from build-ios.sh, with no nested code" >&2
  exit 1
fi
if [ -n "$(find "$app" -iname '*.pem' -print)" ]; then
  echo "sign-ios: $app carries a .pem file; the Debug lab CA never goes into a store build" >&2
  exit 1
fi
if [ -e "$ipa" ]; then
  echo "sign-ios: $ipa already exists" >&2
  exit 1
fi

user_keychains() {
  security list-keychains -d user
  security default-keychain -d user
}

before="$(user_keychains)"
dir="$(mktemp -d "$RUNNER_TEMP/hail-ios-signing.XXXXXX")"
keychain="$dir/signing.keychain-db"
home="$dir/home"

isolated() {
  HOME="$home" "$@"
}

cleanup() {
  if [ -e "$keychain" ]; then
    isolated security delete-keychain "$keychain" || echo "sign-ios: could not delete $keychain" >&2
  fi
  rm -rf "$dir"
  if [ "$(user_keychains)" != "$before" ]; then
    echo "sign-ios: the keychain search list or the default keychain of the user changed while signing" >&2
    exit 1
  fi
}

trap cleanup EXIT
chmod 700 "$dir"
mkdir -m 700 "$home"
umask 022

python3 "$here/release_tool.py" decode-secret IOS_PROVISIONING_PROFILE "$dir/embedded.mobileprovision"
profile="$dir/embedded.mobileprovision"
isolated python3 "$here/release_tool.py" ios-keychain "$keychain"
isolated security cms -D -k "$keychain" -i "$profile" -o "$dir/profile.plist"
team_id="$(python3 "$here/release_tool.py" ios-profile "$dir/profile.plist" --team-id "$APPLE_TEAM_ID")"
isolated security find-identity -p codesigning "$keychain" > "$dir/identities.txt"
signer="$(python3 "$here/release_tool.py" ios-identity "$dir/identities.txt" "$dir/profile.plist" --team-id "$team_id")"
python3 "$here/release_tool.py" ios-entitlements "$dir/app.entitlements" "$dir/profile.plist" --team-id "$team_id"

cp "$profile" "$app/embedded.mobileprovision"
chmod 644 "$app/embedded.mobileprovision"
isolated codesign --force --sign "$signer" --keychain "$keychain" --entitlements "$dir/app.entitlements" \
  --generate-entitlement-der --timestamp=none "$app"
isolated codesign --verify --deep --strict --verbose=2 "$app"
isolated codesign -d --entitlements - --xml "$app" > "$dir/signed.plist" 2>/dev/null
python3 "$here/release_tool.py" same-plist "$dir/app.entitlements" "$dir/signed.plist"

mkdir -p "$dir/ipa/Payload"
ditto "$app" "$dir/ipa/Payload/Hail.app"
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$dir/ipa/Payload" "$dir/Hail.ipa"
python3 "$here/release_tool.py" ios-ipa "$dir/Hail.ipa"
mkdir -p "$out"
mv "$dir/Hail.ipa" "$ipa"
echo "sign-ios: $ipa signed for team $team_id"
