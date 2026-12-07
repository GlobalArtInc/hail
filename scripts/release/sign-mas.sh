#!/usr/bin/env bash
set -euo pipefail

usage="usage: sign-mas.sh <Hail.app> <output directory> <version>"
app="${1:?$usage}"
out="${2:?$usage}"
version="${3:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${RUNNER_TEMP:?}" "${APPLE_TEAM_ID:?}" "${MAS_CERT_PASSWORD:?}"
dir="$RUNNER_TEMP/hail-mas-signing"
keychain="$dir/signing.keychain-db"
main="$app/Contents/MacOS/hail-desktop"
pkg="$out/Hail_${version}_mas.pkg"
wwdr_sha256="dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f"
root_sha256="b0b1730ecbc7ff4505142c49f1295e6eda6bcaed7e2c68c5be91b5a11001f024"

if [ ! -f "$main" ] || [ -e "$app/Contents/Frameworks" ] || [ -e "$app/Contents/embedded.provisionprofile" ]; then
  echo "sign-mas: expected an unsigned $app with hail-desktop and no frameworks" >&2
  exit 1
fi
for path in "$dir" "$pkg"; do
  if [ -e "$path" ]; then
    echo "sign-mas: $path already exists" >&2
    exit 1
  fi
done

read_search_list() {
  local line
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line#\"}"
    line="${line%\"}"
    [ -n "$line" ] && printf '%s\n' "$line"
  done < <(security list-keychains -d user)
}

cleanup() {
  if [ -e "$keychain" ]; then
    security delete-keychain "$keychain" || echo "sign-mas: could not delete $keychain" >&2
  fi
  rm -rf "$dir"
}

mkdir -m 700 "$dir"
trap cleanup EXIT
umask 077

python3 "$here/release_tool.py" decode-secret MAS_PROVISIONING_PROFILE "$dir/embedded.provisionprofile"
profile="$dir/embedded.provisionprofile"
security cms -D -i "$profile" -o "$dir/profile.plist"
team_id="$(python3 "$here/release_tool.py" mas-profile "$dir/profile.plist" --team-id "$APPLE_TEAM_ID")"

curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$dir/AppleWWDRCAG3.cer" \
  https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer
curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$dir/AppleRootCA.cer" \
  https://www.apple.com/appleca/AppleIncRootCertificate.cer
printf '%s  %s\n' "$wwdr_sha256" "$dir/AppleWWDRCAG3.cer" "$root_sha256" "$dir/AppleRootCA.cer" | shasum -a 256 -c -

searched="$(read_search_list)"
password="$(openssl rand -hex 32)"
if [ -n "${GITHUB_ACTIONS:-}" ]; then
  echo "::add-mask::$password"
fi
security create-keychain -p "$password" "$keychain"
if [ "$(read_search_list)" != "$searched" ]; then
  previous=()
  while IFS= read -r line; do
    [ -n "$line" ] && previous+=("$line")
  done <<< "$searched"
  security list-keychains -d user -s ${previous[@]+"${previous[@]}"}
fi
if read_search_list | grep -qxF "$keychain"; then
  echo "sign-mas: the temporary keychain must stay out of the search list" >&2
  exit 1
fi
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$dir/AppleWWDRCAG3.cer" -k "$keychain" -t cert
security import "$dir/AppleRootCA.cer" -k "$keychain" -t cert
python3 "$here/release_tool.py" decode-secret MAS_APP_CERT_P12 "$dir/app.p12"
security import "$dir/app.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/codesign
rm -f "$dir/app.p12"
python3 "$here/release_tool.py" decode-secret MAS_INSTALLER_CERT_P12 "$dir/installer.p12"
security import "$dir/installer.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/productbuild
rm -f "$dir/installer.p12"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" > /dev/null
unset password

identity() {
  local policy="$1" kinds="$2" found
  found="$(security find-identity -v -p "$policy" "$keychain" \
    | sed -n -E "s/^ *[0-9]+\) ([0-9A-F]{40}) \"(($kinds): .* \($team_id\))\"$/\1 \2/p")"
  if [ "$(printf '%s\n' "$found" | grep -c .)" -ne 1 ]; then
    echo "sign-mas: expected one \"$kinds\" identity of team $team_id in the certificates" >&2
    exit 1
  fi
  printf '%s\n' "$found"
}
signer="$(identity codesigning "Apple Distribution")"
installer="$(identity basic "3rd Party Mac Developer Installer|Mac Installer Distribution")"
python3 "$here/release_tool.py" profile-certificate "$dir/profile.plist" "${signer%% *}" \
  --kind "Apple Distribution" --secret MAS_PROVISIONING_PROFILE

python3 "$here/release_tool.py" mas-entitlements app "$dir/app.entitlements" --team-id "$team_id"
python3 "$here/release_tool.py" mas-entitlements helper "$dir/helper.entitlements"
cp "$profile" "$app/Contents/embedded.provisionprofile"
while IFS= read -r -d '' helper; do
  codesign --force --options runtime --timestamp --entitlements "$dir/helper.entitlements" \
    --keychain "$keychain" --sign "${signer%% *}" "$helper"
done < <(find "$app/Contents" -type f -perm -u+x ! -path "$main" -print0)
codesign --force --options runtime --timestamp --entitlements "$dir/app.entitlements" \
  --keychain "$keychain" --sign "${signer%% *}" "$app"
codesign --verify --deep --strict --verbose=2 "$app"
codesign -d --entitlements - --xml "$app" > "$dir/signed.plist" 2>/dev/null
python3 "$here/release_tool.py" same-plist "$dir/app.entitlements" "$dir/signed.plist"

productbuild --component "$app" /Applications --timestamp --keychain "$keychain" \
  --sign "${installer#* }" "$dir/Hail.pkg"
pkgutil --check-signature "$dir/Hail.pkg"
mkdir -p "$out"
mv "$dir/Hail.pkg" "$pkg"
echo "sign-mas: $pkg signed for team $team_id"
