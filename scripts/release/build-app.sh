#!/usr/bin/env bash
set -euo pipefail

out="${1:?usage: build-app.sh <output directory>}"
target="${HAIL_RELEASE_TARGET:-universal-apple-darwin}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
tauri_dir="$root/apps/desktop/src-tauri"

if [ -e "$out/Hail.app" ]; then
  echo "build-app: $out/Hail.app already exists" >&2
  exit 1
fi
mkdir -p "$out"

(cd "$root/apps/desktop" && pnpm tauri build --ci --no-sign --bundles app --target "$target")

target_dir="$(cd "$tauri_dir" && cargo metadata --format-version 1 --no-deps --locked \
  | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
app="$target_dir/$target/release/bundle/macos/Hail.app"
if [ ! -d "$app" ]; then
  echo "build-app: no bundle at $app" >&2
  exit 1
fi
ditto "$app" "$out/Hail.app"
echo "build-app: $out/Hail.app ($target)"
