#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
: "${RUNNER_TEMP:?}" "${GITHUB_ENV:?}"
: "${MACOS_CERTIFICATES_P12_PASSWORD:?}"
dir="$RUNNER_TEMP/hail-signing"
keychain="$dir/signing.keychain-db"
if [ -e "$dir" ]; then
  echo "signing-setup: $dir already exists" >&2
  exit 1
fi
mkdir -m 700 "$dir"
umask 077

python3 "$here/release_tool.py" decode-secret MACOS_PROVISIONING_PROFILE "$dir/embedded.provisionprofile"
security cms -D -i "$dir/embedded.provisionprofile" -o "$dir/profile.plist"
team_id="$(python3 "$here/release_tool.py" profile "$dir/profile.plist")"

password="$(openssl rand -hex 32)"
echo "::add-mask::$password"
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$password" "$keychain"
python3 "$here/release_tool.py" decode-secret MACOS_CERTIFICATES_P12 "$dir/certificates.p12"
security import "$dir/certificates.p12" -k "$keychain" -f pkcs12 -P "$MACOS_CERTIFICATES_P12_PASSWORD" \
  -T /usr/bin/codesign -T /usr/bin/productbuild
rm -f "$dir/certificates.p12"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" > /dev/null
unset password

searched=("$keychain")
while IFS= read -r line; do
  line="${line#"${line%%[![:space:]]*}"}"
  line="${line#\"}"
  line="${line%\"}"
  [ -n "$line" ] && searched+=("$line")
done < <(security list-keychains -d user)
security list-keychains -d user -s "${searched[@]}"

identity() {
  local policy="$1" kind="$2" found
  found="$(security find-identity -v -p "$policy" "$keychain" \
    | sed -n "s/^ *[0-9]*) \([0-9A-F]\{40\}\) \"\($kind: .* ($team_id)\)\"$/\1 \2/p")"
  if [ "$(printf '%s\n' "$found" | grep -c .)" -ne 1 ]; then
    echo "signing-setup: expected one \"$kind\" identity of team $team_id in the certificates" >&2
    exit 1
  fi
  printf '%s\n' "$found"
}
app="$(identity codesigning "Developer ID Application")"
installer="$(identity basic "Developer ID Installer")"
python3 "$here/release_tool.py" profile-certificate "$dir/profile.plist" "${app%% *}"
app_identity="${app#* }"
installer_identity="${installer#* }"

{
  echo "HAIL_KEYCHAIN=$keychain"
  echo "HAIL_TEAM_ID=$team_id"
  echo "HAIL_PROFILE=$dir/embedded.provisionprofile"
  echo "HAIL_APP_IDENTITY=$app_identity"
  echo "HAIL_INSTALLER_IDENTITY=$installer_identity"
} >> "$GITHUB_ENV"
echo "signing-setup: keychain ready for team $team_id"
