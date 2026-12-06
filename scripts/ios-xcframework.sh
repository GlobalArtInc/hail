#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
name="HailBaresip"
out_dir="${HAIL_IOS_XCFRAMEWORK_DIR:-$repo/spikes/ios-callkit/Frameworks}"
output="$out_dir/$name.xcframework"
deployment_target="${IPHONEOS_DEPLOYMENT_TARGET:-15.0}"
targets=(aarch64-apple-ios aarch64-apple-ios-sim)
required_libs=(baresip re opus g722 ssl crypto)
required_symbols=(_baresip_init _mod_table _exports_audiounit _re_main _SSL_CTX_new _opus_encoder_create _g722_encoder_new)
expected_slices="ios-arm64 arm64 ios device
ios-arm64-simulator arm64 ios simulator"
stage=""

die() {
  echo "ios-xcframework: $*" >&2
  exit 1
}

cleanup() {
  if [ -n "$stage" ]; then
    rm -rf "$stage"
  fi
}

sdk_for() {
  case "$1" in
    aarch64-apple-ios) echo iphoneos ;;
    aarch64-apple-ios-sim) echo iphonesimulator ;;
    *) die "no SDK is known for target $1" ;;
  esac
}

expected_platforms() {
  case "$1" in
    aarch64-apple-ios) printf '%s\n' "2 " "2 LC_VERSION_MIN_IPHONEOS " "LC_VERSION_MIN_IPHONEOS " ;;
    aarch64-apple-ios-sim) printf '%s\n' "7 " ;;
    *) die "no Mach-O platform is known for target $1" ;;
  esac
}

require_tools() {
  local tool
  for tool in cargo rustup jq plutil git; do
    command -v "$tool" >/dev/null || die "$tool is not installed"
  done
  for tool in xcodebuild libtool lipo otool nm; do
    xcrun --find "$tool" >/dev/null || die "xcrun cannot find $tool; install Xcode and select it with xcode-select -s"
  done
}

require_sdks() {
  local target sdk
  for target in "${targets[@]}"; do
    sdk="$(sdk_for "$target")"
    xcrun --sdk "$sdk" --show-sdk-path >/dev/null || die "the $sdk SDK is missing; install Xcode with the iOS platform and select it with xcode-select -s"
  done
}

require_ignored_output() {
  git -C "$repo" check-ignore -q "$output/Info.plist" || die "$output is not ignored by git; refusing to write build artifacts there"
}

find_lib() {
  local lib="$1" json="$2" dirs dir found=""
  dirs="$(jq -r --arg lib "static=$lib" 'select(.reason == "build-script-executed" and any(.linked_libs[]; . == $lib)) | .linked_paths[] | sub("^[a-z-]+="; "")' "$json")"
  while IFS= read -r dir; do
    if [ -n "$dir" ] && [ -f "$dir/lib$lib.a" ]; then
      [ -z "$found" ] || die "lib$lib.a is reported in more than one directory"
      found="$dir/lib$lib.a"
    fi
  done <<<"$dirs"
  [ -n "$found" ] || die "cargo did not report lib$lib.a"
  echo "$found"
}

verify_slice() {
  local lib="$1" target="$2" archs platforms symbols symbol
  archs="$(xcrun lipo -archs "$lib")"
  [ "$archs" = "arm64" ] || die "$lib has architectures '$archs', expected arm64"
  platforms="$(xcrun otool -l "$lib" | awk '$1 == "cmd" && $2 ~ /^LC_VERSION_MIN_/ { print $2 } $1 == "platform" { print $2 }' | sort -u | tr '\n' ' ')"
  grep -qxF "$platforms" <<<"$(expected_platforms "$target")" || die "$lib has platforms '$platforms', not the ones of $target"
  symbols="$(xcrun nm -gU "$lib" | awk 'NF >= 3 { print $NF }' | sort -u)"
  for symbol in "${required_symbols[@]}"; do
    grep -qxF "$symbol" <<<"$symbols" || die "$lib does not define $symbol"
  done
}

build_slice() {
  local target="$1" sdk json lib path re_lib libs=()
  sdk="$(sdk_for "$target")"
  rustup target add "$target" >&2
  json="$stage/$target.json"
  IPHONEOS_DEPLOYMENT_TARGET="$deployment_target" \
    cargo build --manifest-path "$repo/Cargo.toml" -p hail-sip-sys --release --locked \
    --target "$target" --message-format=json-render-diagnostics >"$json"
  for lib in "${required_libs[@]}"; do
    path="$(find_lib "$lib" "$json")"
    libs+=("$path")
  done
  mkdir -p "$stage/$target/Headers"
  xcrun --sdk "$sdk" libtool -static -no_warning_for_no_symbols -o "$stage/$target/lib$name.a" "${libs[@]}"
  re_lib="$(find_lib re "$json")"
  cp -R "$(dirname "$(dirname "$re_lib")")/include/re/." "$stage/$target/Headers/"
  cp "$repo/third_party/baresip/include/baresip.h" "$stage/$target/Headers/"
  verify_slice "$stage/$target/lib$name.a" "$target"
}

verify_xcframework() {
  local framework="$1" plist slices paths path
  [ -f "$framework/Info.plist" ] || die "$framework/Info.plist is missing"
  plist="$(plutil -convert json -o - "$framework/Info.plist")"
  slices="$(jq -r '.AvailableLibraries[] | "\(.LibraryIdentifier) \(.SupportedArchitectures | join(",")) \(.SupportedPlatform) \(.SupportedPlatformVariant // "device")"' <<<"$plist" | sort)"
  [ "$slices" = "$expected_slices" ] || die "$framework has slices '$slices', expected '$expected_slices'"
  paths="$(jq -r '.AvailableLibraries[] | "\(.LibraryIdentifier)/\(.LibraryPath)"' <<<"$plist")"
  while IFS= read -r path; do
    [ -f "$framework/$path" ] || die "$framework/$path is missing"
  done <<<"$paths"
}

main() {
  local target args=()
  require_tools
  require_sdks
  require_ignored_output
  trap cleanup EXIT
  stage="$(mktemp -d "${TMPDIR:-/tmp}/hail-ios-xcframework.XXXXXX")"
  for target in "${targets[@]}"; do
    build_slice "$target"
    args+=(-library "$stage/$target/lib$name.a" -headers "$stage/$target/Headers")
  done
  xcrun xcodebuild -create-xcframework "${args[@]}" -output "$stage/$name.xcframework" >&2
  verify_xcframework "$stage/$name.xcframework"
  mkdir -p "$out_dir"
  rm -rf "$output"
  mv "$stage/$name.xcframework" "$output"
  echo "$output"
}

main "$@"
