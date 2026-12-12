#!/usr/bin/env bash
set -euo pipefail

version="2.49.1"
archive_sha256="85a9fc411a8d0c1679093b9cd56f6cc4d6b360758eb8a0819cc730e10730f63b"
url="https://github.com/yonaskolb/XcodeGen/releases/download/${version}/xcodegen.zip"

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tools="$repo/.tools"
binary="$tools/bin/xcodegen"
work=""

die() {
  echo "ios-tools: $*" >&2
  exit 1
}

cleanup() {
  if [ -n "$work" ]; then
    rm -rf "$work"
  fi
}
trap cleanup EXIT

if [ -x "$binary" ] && [ -d "$tools/share/xcodegen" ]; then
  installed="$("$binary" --version 2>/dev/null | sed -n 's/^Version: *//p')"
  if [ "$installed" = "$version" ]; then
    echo "ios-tools: xcodegen $version is already installed at $binary"
    exit 0
  fi
fi

mkdir -p "$tools"
work="$(mktemp -d "$tools/.download.XXXXXX")"
archive="$work/xcodegen.zip"

curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
  --output "$archive" "$url"

actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
if [ "$actual" != "$archive_sha256" ]; then
  die "SHA-256 mismatch for $url: expected $archive_sha256, got $actual"
fi

entries="$(unzip -Z1 "$archive")"
if printf '%s\n' "$entries" | grep -qv '^xcodegen/' || printf '%s\n' "$entries" | grep -q '\.\.'; then
  die "the archive holds paths outside xcodegen/"
fi

unzip -q "$archive" -d "$work/unpacked"
[ -x "$work/unpacked/xcodegen/bin/xcodegen" ] || die "the archive has no xcodegen/bin/xcodegen"
[ -d "$work/unpacked/xcodegen/share/xcodegen" ] || die "the archive has no xcodegen/share/xcodegen"

rm -rf "$tools/bin/xcodegen" "$tools/share/xcodegen"
mkdir -p "$tools/bin" "$tools/share"
mv "$work/unpacked/xcodegen/bin/xcodegen" "$binary"
mv "$work/unpacked/xcodegen/share/xcodegen" "$tools/share/xcodegen"

installed="$("$binary" --version | sed -n 's/^Version: *//p')"
[ "$installed" = "$version" ] || die "installed xcodegen reports '$installed', expected $version"
echo "ios-tools: installed xcodegen $version at $binary"
