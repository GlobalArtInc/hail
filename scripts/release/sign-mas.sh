#!/usr/bin/env bash
set -euo pipefail

usage="usage: sign-mas.sh <Hail.app> <output directory> <version>"
app="${1:?$usage}"
out="${2:?$usage}"
version="${3:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
python3 "$here/release_tool.py" refuse-preview "$app"
: "${RUNNER_TEMP:?}" "${APPLE_TEAM_ID:?}" "${MAS_CERT_PASSWORD:?}"
dir="$RUNNER_TEMP/hail-mas-signing"
keychain="$dir/signing.keychain-db"
home="$dir/home"
main="$app/Contents/MacOS/hail-desktop"
pkg="$out/Hail_${version}_mas.pkg"
apple_certificates=(
  "https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f"
  "https://www.apple.com/certificateauthority/AppleWWDRCAG4.cer ea4757885538dd8cb59ff4556f676087d83c85e70902c122e42c0808b5bce14c"
  "https://www.apple.com/certificateauthority/AppleWWDRCAG5.cer 53fd008278e5a595fe1e908ae9c5e5675f26243264a5a6438c023e3ce2870760"
  "https://www.apple.com/certificateauthority/AppleWWDRCAG6.cer bdd4ed6e74691f0c2bfd01be0296197af1379e0418e2d300efa9c3bef642ca30"
  "https://www.apple.com/appleca/AppleIncRootCertificate.cer b0b1730ecbc7ff4505142c49f1295e6eda6bcaed7e2c68c5be91b5a11001f024"
  "https://www.apple.com/certificateauthority/AppleRootCA-G3.cer 63343abfb89a6a03ebb57e9b3f5fa7be7c4f5c756f3017b3a8c488c3653e9179"
)

if [ ! -f "$main" ] || [ -e "$app/Contents/Frameworks" ] || [ -e "$app/Contents/embedded.provisionprofile" ]; then
  echo "sign-mas: expected an unsigned $app with hail-desktop and no frameworks" >&2
  exit 1
fi
case "$dir" in
  *[!A-Za-z0-9/._-]*)
    echo "sign-mas: $dir may hold only letters, digits, /, ., _ and -" >&2
    exit 1
    ;;
esac
for path in "$dir" "$pkg"; do
  if [ -e "$path" ]; then
    echo "sign-mas: $path already exists" >&2
    exit 1
  fi
done
hosted=""
if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then
  hosted=1
fi
listed=""

read_search_list() {
  local line
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line#\"}"
    line="${line%\"}"
    [ -n "$line" ] && printf '%s\n' "$line"
  done < <(security list-keychains -d user)
}

read_default_keychain() {
  security default-keychain -d user 2> /dev/null || echo none
}

cleanup() {
  local restored=1
  if [ -n "$listed" ]; then
    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""
    if [ "$(read_search_list)" != "$searched" ]; then
      restored=""
    fi
  fi
  if [ -e "$keychain" ]; then
    HOME="$home" security delete-keychain "$keychain" || echo "sign-mas: could not delete $keychain" >&2
  fi
  rm -rf "$dir"
  if [ -z "$restored" ]; then
    echo "sign-mas: the keychain search list was not restored" >&2
    exit 1
  fi
}

mkdir -m 700 "$dir"
trap cleanup EXIT
umask 022

python3 "$here/release_tool.py" decode-secret MAS_PROVISIONING_PROFILE "$dir/embedded.provisionprofile"
profile="$dir/embedded.provisionprofile"
security cms -D -i "$profile" -o "$dir/profile.plist"
team_id="$(python3 "$here/release_tool.py" mas-profile "$dir/profile.plist" --team-id "$APPLE_TEAM_ID")"

mkdir "$dir/apple"
for entry in "${apple_certificates[@]}"; do
  url="${entry% *}"
  certificate="$dir/apple/${url##*/}"
  curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$certificate" "$url"
  printf '%s  %s\n' "${entry##* }" "$certificate" | shasum -a 256 -c -
done

searched="$(read_search_list)"
default_keychain="$(read_default_keychain)"
previous=()
while IFS= read -r line; do
  if [ -n "$line" ]; then
    previous+=("$line")
  fi
done <<< "$searched"
password="$(openssl rand -hex 32)"
if [ -n "${GITHUB_ACTIONS:-}" ]; then
  echo "::add-mask::$password"
fi
mkdir -m 700 "$home"
printf 'create-keychain -p "%s" "%s"\n' "$password" "$keychain" | HOME="$home" security -i
chmod 600 "$keychain"
if [ "$(read_search_list)" != "$searched" ] || [ "$(read_default_keychain)" != "$default_keychain" ]; then
  echo "sign-mas: creating the temporary keychain changed the keychain search list or the default keychain" >&2
  exit 1
fi
security set-keychain-settings -lut 900 "$keychain"
printf 'unlock-keychain -p "%s" "%s"\n' "$password" "$keychain" | security -i
for entry in "${apple_certificates[@]}"; do
  url="${entry% *}"
  security import "$dir/apple/${url##*/}" -k "$keychain" -t cert
done
python3 "$here/release_tool.py" decode-secret MAS_APP_CERT_P12 "$dir/app.p12"
security import "$dir/app.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/codesign
rm -f "$dir/app.p12"
python3 "$here/release_tool.py" decode-secret MAS_INSTALLER_CERT_P12 "$dir/installer.p12"
security import "$dir/installer.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/productbuild
rm -f "$dir/installer.p12"
printf 'set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "%s" "%s"\n' "$password" "$keychain" \
  | security -i > /dev/null
unset password
if [ -n "$hosted" ]; then
  listed=1
  security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}
  if [ "$(read_search_list)" != "$(printf '%s\n' "$keychain" ${previous[@]+"${previous[@]}"})" ]; then
    echo "sign-mas: on a hosted runner the temporary keychain must lead the search list" >&2
    exit 1
  fi
fi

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
chmod 644 "$app/Contents/embedded.provisionprofile"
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
