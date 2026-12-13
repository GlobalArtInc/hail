#!/usr/bin/env bash
set -euo pipefail

usage="usage: sign-ios.sh <Hail.app> <output directory> <version>"
app="${1:?$usage}"
out="${2:?$usage}"
version="${3:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${RUNNER_TEMP:?}" "${APPLE_TEAM_ID:?}"
ipa="$out/Hail_${version}_ios.ipa"
apple_certificates=(
  "https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f"
  "https://www.apple.com/certificateauthority/AppleWWDRCAG4.cer ea4757885538dd8cb59ff4556f676087d83c85e70902c122e42c0808b5bce14c"
  "https://www.apple.com/certificateauthority/AppleWWDRCAG5.cer 53fd008278e5a595fe1e908ae9c5e5675f26243264a5a6438c023e3ce2870760"
  "https://www.apple.com/certificateauthority/AppleWWDRCAG6.cer bdd4ed6e74691f0c2bfd01be0296197af1379e0418e2d300efa9c3bef642ca30"
  "https://www.apple.com/appleca/AppleIncRootCertificate.cer b0b1730ecbc7ff4505142c49f1295e6eda6bcaed7e2c68c5be91b5a11001f024"
  "https://www.apple.com/certificateauthority/AppleRootCA-G3.cer 63343abfb89a6a03ebb57e9b3f5fa7be7c4f5c756f3017b3a8c488c3653e9179"
)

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
hosted=""
if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then
  hosted=1
fi

user_keychains() {
  security list-keychains -d user && security default-keychain -d user
}

read_search_list() {
  local line
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line#\"}"
    line="${line%\"}"
    if [ -n "$line" ]; then
      printf '%s\n' "$line"
    fi
  done < <(security list-keychains -d user)
}

if ! before="$(user_keychains)"; then
  echo "sign-ios: security could not read the keychain search list or the default keychain of the user" >&2
  exit 1
fi
previous=()
while IFS= read -r line; do
  previous+=("$line")
done < <(read_search_list)
dir="$(mktemp -d "$RUNNER_TEMP/hail-ios-signing.XXXXXX")"
keychain="$dir/signing.keychain-db"
home="$dir/home"

isolated() {
  if [ -n "$hosted" ]; then
    "$@"
  else
    HOME="$home" "$@"
  fi
}

cleanup() {
  local restored=1
  if [ -n "$hosted" ]; then
    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""
  fi
  if [ -e "$keychain" ]; then
    isolated security delete-keychain "$keychain" || echo "sign-ios: could not delete $keychain" >&2
  fi
  rm -rf "$dir"
  if [ -z "$restored" ] || [ "$(user_keychains)" != "$before" ]; then
    echo "sign-ios: the keychain search list or the default keychain of the user changed while signing" >&2
    if [ -e "$ipa" ]; then
      echo "sign-ios: $ipa was already written; check the search list before uploading it" >&2
    fi
    exit 1
  fi
}

trap cleanup EXIT
chmod 700 "$dir"
mkdir -m 700 "$home"
umask 022

mkdir "$dir/apple"
certificates=()
for entry in "${apple_certificates[@]}"; do
  url="${entry% *}"
  certificate="$dir/apple/${url##*/}"
  curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$certificate" "$url"
  printf '%s  %s\n' "${entry##* }" "$certificate" | shasum -a 256 -c -
  certificates+=("$certificate")
done

python3 "$here/release_tool.py" decode-secret IOS_PROVISIONING_PROFILE "$dir/embedded.mobileprovision"
profile="$dir/embedded.mobileprovision"
isolated python3 "$here/release_tool.py" ios-keychain "$keychain" "${certificates[@]}"
unset MAS_APP_CERT_P12 MAS_CERT_PASSWORD IOS_PROVISIONING_PROFILE
if [ -n "$hosted" ]; then
  security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}
  if [ "$(read_search_list)" != "$(printf '%s\n' "$keychain" ${previous[@]+"${previous[@]}"})" ]; then
    echo "sign-ios: on a hosted runner the signing keychain must lead the search list" >&2
    exit 1
  fi
fi
isolated security cms -D -k "$keychain" -i "$profile" -o "$dir/profile.plist"
team_id="$(python3 "$here/release_tool.py" ios-profile "$dir/profile.plist" --team-id "$APPLE_TEAM_ID")"
isolated security find-identity -p codesigning "$keychain" > "$dir/identities.txt"
signer="$(python3 "$here/release_tool.py" ios-identity "$dir/identities.txt" "$dir/profile.plist" --team-id "$team_id")"
python3 "$here/release_tool.py" ios-entitlements "$dir/app.entitlements" "$dir/profile.plist" --team-id "$team_id"

cp "$profile" "$app/embedded.mobileprovision"
chmod 644 "$app/embedded.mobileprovision"
if ! isolated codesign --force --sign "$signer" --keychain "$keychain" --entitlements "$dir/app.entitlements" \
  --generate-entitlement-der --timestamp=none "$app"; then
  echo "sign-ios: codesign failed; 'unable to build chain' or 'no identity found' above means the chain from the certificate of MAS_APP_CERT_P12 to an Apple WWDR intermediate and Apple's root could not be built" >&2
  exit 1
fi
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
