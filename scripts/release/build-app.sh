#!/usr/bin/env bash
set -euo pipefail

out="${1:?usage: build-app.sh <output directory>}"
target="${HAIL_RELEASE_TARGET:-universal-apple-darwin}"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
tauri_dir="$root/apps/desktop/src-tauri"

case "${HAIL_PREVIEW_KEYCHAIN:-}" in
  "" | 0)
    kind=release
    name=Hail.app
    ;;
  1)
    kind=preview
    name=Hail-preview.app
    ;;
  *)
    echo "build-app: HAIL_PREVIEW_KEYCHAIN must be 1, 0 or unset" >&2
    exit 1
    ;;
esac

if [ -e "$out/$name" ]; then
  echo "build-app: $out/$name already exists" >&2
  exit 1
fi
mkdir -p "$out"

build=(pnpm tauri build --ci --no-sign --bundles app --target "$target")
if [ "$kind" = preview ]; then
  build+=(--features preview-keychain)
fi
(cd "$root/apps/desktop" && "${build[@]}")

target_dir="$(cd "$tauri_dir" && cargo metadata --format-version 1 --no-deps --locked \
  | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
app="$target_dir/$target/release/bundle/macos/Hail.app"
if [ ! -d "$app" ]; then
  echo "build-app: no bundle at $app" >&2
  exit 1
fi
ditto "$app" "$out/$name"
built="$(python3 "$here/release_tool.py" build-kind "$out/$name")"
if [ "$built" != "$kind" ]; then
  rm -rf "${out:?}/$name"
  echo "build-app: asked for a $kind build but the bundle is a $built build; removed it" >&2
  exit 1
fi
if [ "$kind" = preview ]; then
  echo "build-app: $out/$name ($target) is a PREVIEW build: secrets default to the login keychain; not for release"
else
  echo "build-app: $out/$name ($target)"
fi
