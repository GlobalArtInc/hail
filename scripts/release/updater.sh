#!/usr/bin/env bash
set -euo pipefail

usage="usage: updater.sh <Hail.app> <output directory> <version> <download URL prefix>"
app="${1:?$usage}"
out="${2:?$usage}"
version="${3:?$usage}"
prefix="${4:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
: "${TAURI_SIGNING_PRIVATE_KEY:?}"
python3 "$here/release_tool.py" refuse-preview "$app"
unset TAURI_SIGNING_PRIVATE_KEY_PATH TAURI_PRIVATE_KEY TAURI_PRIVATE_KEY_PATH TAURI_PRIVATE_KEY_PASSWORD
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-updater.XXXXXX")"
trap 'rm -rf "$work"' EXIT

name="Hail_${version}_universal.app.tar.gz"
archive="$out/$name"
manifest="$out/latest.json"
for file in "$archive" "$archive.sig" "$manifest"; do
  if [ -e "$file" ]; then
    echo "updater: $file already exists" >&2
    exit 1
  fi
done

COPYFILE_DISABLE=1 tar -czf "$archive" -C "$(dirname "$app")" "$(basename "$app")"
(cd "$root/apps/desktop" && pnpm tauri signer sign --app-version "$version" "$archive" > /dev/null)
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD

python3 "$here/release_tool.py" minisign-files "$archive.sig" "$work"
minisign -V -q -p "$work/updater.pub" -x "$work/updater.minisig" -m "$archive"
python3 "$here/release_tool.py" manifest --version "$version" --signature "$archive.sig" \
  --url "$prefix/$name" --out "$manifest"
echo "updater: $name signed and verified against plugins.updater.pubkey; $manifest written"
