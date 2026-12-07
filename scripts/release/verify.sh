#!/usr/bin/env bash
set -euo pipefail

usage="usage: verify.sh <dry-run|release> <Hail.app> <.dmg> <.pkg>"
mode="${1:?$usage}"
app="${2:?$usage}"
dmg="${3:?$usage}"
pkg="${4:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-verify.XXXXXX")"
trap 'rm -rf "$work"' EXIT

if [ "$mode" = release ]; then
  python3 "$here/release_tool.py" refuse-preview "$app"
fi
kind="$(python3 "$here/release_tool.py" build-kind "$app")"

codesign --verify --deep --strict --verbose=2 "$app"
hdiutil verify "$dmg"
pkgutil --expand "$pkg" "$work/expanded"
info="$work/expanded/component.pkg/PackageInfo"
if ! grep -q 'install-location="/Applications"' "$info" || grep -q '<relocate>' "$info"; then
  echo "verify: the package must install Hail.app into /Applications without relocation" >&2
  exit 1
fi

case "$mode" in
  dry-run)
    echo "verify: dry run, the bundle is ad-hoc signed; Gatekeeper and notarisation checks skipped"
    if [ "$kind" = preview ]; then
      echo "verify: PREVIEW build, secrets default to the login keychain; not for release"
    fi
    ;;
  release)
    spctl --assess --type execute --verbose=4 "$app"
    xcrun stapler validate "$app"
    codesign --verify --strict --verbose=2 "$dmg"
    spctl --assess --type open --context context:primary-signature --verbose=4 "$dmg"
    xcrun stapler validate "$dmg"
    pkgutil --check-signature "$pkg"
    spctl --assess --type install --verbose=4 "$pkg"
    xcrun stapler validate "$pkg"
    ;;
  *)
    echo "verify: unknown mode $mode" >&2
    exit 1
    ;;
esac
echo "verify: $mode checks passed ($kind build)"
