#!/usr/bin/env bash
set -euo pipefail

usage="usage: build-ios.sh <work directory> <build number>"
out="${1:?$usage}"
build="${2:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
ios="$root/apps/ios"
core="$ios/Packages/HailCore"

if [ "$(python3 "$here/release_tool.py" build-number "$build" 0)" != "$build" ]; then
  echo "build-ios: the build number must be a positive whole number without leading zeros" >&2
  exit 1
fi
version="$(python3 "$here/release_tool.py" mas-version)"
if [ ! -f "$core/Frameworks/HailCoreFFI.xcframework/Info.plist" ] || [ ! -s "$core/Sources/HailCoreFFI/hail_ffi.swift" ]; then
  echo "build-ios: the iOS core is missing; run scripts/ios-core.sh first" >&2
  exit 1
fi
for path in "$out/Hail.app" "$out/derived"; do
  if [ -e "$path" ]; then
    echo "build-ios: $path already exists" >&2
    exit 1
  fi
done
mkdir -p "$out"

"$root/scripts/ios-tools.sh"
(cd "$ios" && "$root/.tools/bin/xcodegen" generate)
xcodebuild build -project "$ios/Hail.xcodeproj" -scheme Hail -configuration Release \
  -destination 'generic/platform=iOS' -derivedDataPath "$out/derived" \
  CODE_SIGNING_ALLOWED=NO MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$build"

app="$out/derived/Build/Products/Release-iphoneos/Hail.app"
if [ ! -d "$app" ]; then
  echo "build-ios: no app at $app" >&2
  exit 1
fi
ditto "$app" "$out/Hail.app"
info="$out/Hail.app/Info.plist"
if [ "$(plutil -extract CFBundleShortVersionString raw "$info")" != "$version" ] \
  || [ "$(plutil -extract CFBundleVersion raw "$info")" != "$build" ]; then
  echo "build-ios: $info does not hold version $version and build $build" >&2
  exit 1
fi
echo "build-ios: $out/Hail.app (iOS, version $version, build $build, unsigned)"
