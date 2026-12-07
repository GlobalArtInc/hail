#!/usr/bin/env bash
set -euo pipefail

usage="usage: verify-mas.sh <Hail.app> <.pkg> <version> <build number>"
app="${1:?$usage}"
pkg="${2:?$usage}"
version="${3:?$usage}"
build="${4:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
python3 "$here/release_tool.py" refuse-preview "$app"
: "${APPLE_TEAM_ID:?}"
main="$app/Contents/MacOS/hail-desktop"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-verify-mas.XXXXXX")"
trap 'rm -rf "$work"' EXIT

codesign --verify --deep --strict --verbose=2 "$app"
codesign -d --entitlements - --xml "$app" > "$work/signed.plist" 2>/dev/null
codesign -d --verbose=2 "$app" 2> "$work/details.txt"
index=0
while IFS= read -r -d '' helper; do
  index=$((index + 1))
  codesign -d --entitlements - --xml "$helper" > "$work/helper-$index.plist" 2>/dev/null
done < <(find "$app/Contents" -type f -perm -u+x ! -path "$main" -print0)
if [ -f "$app/Contents/embedded.provisionprofile" ]; then
  security cms -D -i "$app/Contents/embedded.provisionprofile" -o "$work/profile.plist"
fi
lipo -archs "$main" > "$work/archs.txt"
python3 "$here/release_tool.py" mas-verify "$work" "$app" --team-id "$APPLE_TEAM_ID" --version "$version" --build "$build"

pkgutil --check-signature "$pkg" > "$work/pkg-signature.txt"
if ! grep -Eq "(3rd Party Mac Developer Installer|Mac Installer Distribution): .* \\($APPLE_TEAM_ID\\)" "$work/pkg-signature.txt"; then
  echo "verify-mas: the package is not signed by the store installer certificate of team $APPLE_TEAM_ID" >&2
  exit 1
fi
pkgutil --expand "$pkg" "$work/expanded"
infos=("$work"/expanded/*.pkg/PackageInfo)
if [ "${#infos[@]}" -ne 1 ] || [ ! -f "${infos[0]}" ] \
  || ! grep -qF 'identifier="dev.globalart.hail"' "${infos[0]}" \
  || ! grep -qF 'install-location="/Applications"' "${infos[0]}"; then
  echo "verify-mas: the package must hold one component dev.globalart.hail for /Applications" >&2
  exit 1
fi
echo "verify-mas: $(basename "$pkg") holds Hail $version ($build), sandboxed and signed for team $APPLE_TEAM_ID"
