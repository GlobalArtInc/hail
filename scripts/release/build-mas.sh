#!/usr/bin/env bash
set -euo pipefail

usage="usage: build-mas.sh <output directory> <build number>"
out="${1:?$usage}"
build="${2:?$usage}"
target="universal-apple-darwin"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
tauri_dir="$root/apps/desktop/src-tauri"

if [ "$(python3 "$here/release_tool.py" build-number "$build" 0)" != "$build" ]; then
  echo "build-mas: the build number must be a positive whole number without leading zeros" >&2
  exit 1
fi
if [ -e "$out/Hail.app" ]; then
  echo "build-mas: $out/Hail.app already exists" >&2
  exit 1
fi
mkdir -p "$out"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-build-mas.XXXXXX")"
trap 'rm -rf "$work"' EXIT

printf '{"bundle":{"macOS":{"bundleVersion":"%s"}}}\n' "$build" > "$work/build.json"
(cd "$root/apps/desktop" && pnpm tauri build --ci --no-sign --bundles app --target "$target" --features mas \
  --config "$tauri_dir/tauri.mas.conf.json" --config "$work/build.json")

target_dir="$(cd "$tauri_dir" && cargo metadata --format-version 1 --no-deps --locked \
  | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
app="$target_dir/$target/release/bundle/macos/Hail.app"
if [ ! -d "$app" ]; then
  echo "build-mas: no bundle at $app" >&2
  exit 1
fi
ditto "$app" "$out/Hail.app"
info="$out/Hail.app/Contents/Info.plist"
plutil -insert ITSAppUsesNonExemptEncryption -bool NO "$info"
if [ "$(plutil -extract ITSAppUsesNonExemptEncryption raw "$info")" != false ]; then
  echo "build-mas: $info does not hold ITSAppUsesNonExemptEncryption false" >&2
  exit 1
fi
echo "build-mas: $out/Hail.app ($target, store build $build)"
