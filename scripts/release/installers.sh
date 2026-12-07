#!/usr/bin/env bash
set -euo pipefail

usage="usage: installers.sh <dry-run|release> <Hail.app> <output directory> <version>"
mode="${1:?$usage}"
app="${2:?$usage}"
out="${3:?$usage}"
version="${4:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-installers.XXXXXX")"
trap 'rm -rf "$work"' EXIT

case "$mode" in
  dry-run) ;;
  release)
    python3 "$here/release_tool.py" refuse-preview "$app"
    : "${HAIL_KEYCHAIN:?}" "${HAIL_APP_IDENTITY:?}" "${HAIL_INSTALLER_IDENTITY:?}"
    ;;
  *)
    echo "installers: unknown mode $mode" >&2
    exit 1
    ;;
esac

kind="$(python3 "$here/release_tool.py" build-kind "$app")"
if [ "$kind" = preview ]; then
  name=Hail-preview
  suffix=-preview
else
  name=Hail
  suffix=""
fi
dmg="$out/Hail_${version}_universal${suffix}.dmg"
pkg="$out/Hail_${version}_universal${suffix}.pkg"
for file in "$dmg" "$pkg"; do
  if [ -e "$file" ]; then
    echo "installers: $file already exists" >&2
    exit 1
  fi
done

mkdir "$work/dmg"
ditto "$app" "$work/dmg/$name.app"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -volname Hail -srcfolder "$work/dmg" -fs HFS+ -format UDZO -ov "$work/Hail.dmg"
mv "$work/Hail.dmg" "$dmg"

mkdir "$work/root"
ditto "$app" "$work/root/$name.app"
pkgbuild --analyze --root "$work/root" "$work/component.plist"
plutil -replace 0.BundleIsRelocatable -bool NO "$work/component.plist"
pkgbuild --root "$work/root" --component-plist "$work/component.plist" \
  --identifier dev.globalart.hail --version "$version" --install-location /Applications \
  "$work/component.pkg"

if [ "$mode" = release ]; then
  codesign --force --timestamp --keychain "$HAIL_KEYCHAIN" --sign "$HAIL_APP_IDENTITY" "$dmg"
  productbuild --package "$work/component.pkg" --timestamp \
    --keychain "$HAIL_KEYCHAIN" --sign "$HAIL_INSTALLER_IDENTITY" "$pkg"
else
  productbuild --package "$work/component.pkg" "$pkg"
fi
echo "installers: $dmg and $pkg ($mode, $kind build)"
