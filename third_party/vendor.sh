#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
manifest="$root/sources.tsv"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

prune() {
  local dir="$1" name="$2"
  case "$name" in
    re|baresip)
      rm -rf "$dir/.clangd" "$dir/.github" "$dir/.gitignore"
      ;;
    opus)
      find "$dir/dnn" -maxdepth 1 -type f -name '*_data.c' -delete
      ;;
    libg722)
      find "$dir" -mindepth 1 -maxdepth 1 \
        ! -name LICENSE ! -name README.md ! -name 'g722*.h' \
        ! -name g722_encode.c ! -name g722_decode.c \
        -exec rm -rf {} +
      ;;
    *)
      echo "no prune rule for $name" >&2
      exit 1
      ;;
  esac
}

wanted() {
  local name="$1"
  shift
  [ "$#" -eq 0 ] && return 0
  local w
  for w in "$@"; do
    [ "$w" = "$name" ] && return 0
  done
  return 1
}

while IFS=$'\t' read -r name kind version commit url sha256 spdx license_file homepage; do
  [ "$name" = "name" ] && continue
  wanted "$name" "$@" || continue
  archive="$work/$name.tar.gz"
  curl -fsSL -o "$archive" "$url"
  actual="$(sha256_of "$archive")"
  if [ "$actual" != "$sha256" ]; then
    echo "$name: sha256 mismatch: expected $sha256, got $actual" >&2
    exit 1
  fi
  stage="$work/$name"
  mkdir -p "$stage"
  case "$kind" in
    git|release)
      tar -xzf "$archive" -C "$stage" --strip-components=1
      prune "$stage" "$name"
      rm -rf "${root:?}/$name"
      mv "$stage" "$root/$name"
      ;;
    crate)
      tar -xzf "$archive" -C "$stage" --strip-components=1
      rm -rf "${root:?}/$name"
      mkdir -p "$root/$name"
      cp "$stage/$license_file" "$root/$name/$(basename "$license_file")"
      ;;
    *)
      echo "$name: unknown kind $kind" >&2
      exit 1
      ;;
  esac
  echo "$name $version ($commit) vendored"
done < "$manifest"
