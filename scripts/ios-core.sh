#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
package="$repo/apps/ios/Packages/HailCore"
name="HailCoreFFI"
module="hail_ffiFFI"
output="$package/Frameworks/$name.xcframework"
bindings="$package/Sources/HailCoreFFI/hail_ffi.swift"
host_target="aarch64-apple-darwin"
targets=(aarch64-apple-ios aarch64-apple-ios-sim "$host_target")
common_symbols=(
  _baresip_init
  _SSL_CTX_new
  _opus_encoder_create
  _uniffi_hail_ffi_checksum_func_start_core
  _uniffi_hail_ffi_checksum_func_core_version
  _uniffi_hail_ffi_checksum_method_hailcore_execute
  _uniffi_hail_ffi_checksum_method_hailcore_subscribe
  _uniffi_hail_ffi_checksum_method_hailcore_shutdown
)
frameworks=(CoreFoundation CoreAudio AudioToolbox SystemConfiguration Security)
system_libs=(resolv iconv)
expected_slices="ios-arm64 arm64 ios device
ios-arm64-simulator arm64 ios simulator
macos-arm64 arm64 macos device"
private_symbol="SCDynamicStore"
private_exception="HAIL_IOS_ALLOW_SCDYNAMICSTORE"
stage=""

export IPHONEOS_DEPLOYMENT_TARGET=17.0
export MACOSX_DEPLOYMENT_TARGET=14.0

die() {
  echo "ios-core: $*" >&2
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
    aarch64-apple-darwin) echo macosx ;;
    *) die "no SDK is known for target $1" ;;
  esac
}

clang_target_for() {
  case "$1" in
    aarch64-apple-ios) echo "arm64-apple-ios$IPHONEOS_DEPLOYMENT_TARGET" ;;
    aarch64-apple-ios-sim) echo "arm64-apple-ios$IPHONEOS_DEPLOYMENT_TARGET-simulator" ;;
    *) die "no probe link is made for target $1" ;;
  esac
}

expected_platforms() {
  case "$1" in
    aarch64-apple-ios) printf '%s\n' "2 " "2 LC_VERSION_MIN_IPHONEOS " "LC_VERSION_MIN_IPHONEOS " ;;
    aarch64-apple-ios-sim) printf '%s\n' "7 " ;;
    aarch64-apple-darwin) printf '%s\n' "1 " "1 LC_VERSION_MIN_MACOSX " "LC_VERSION_MIN_MACOSX " ;;
    *) die "no Mach-O platform is known for target $1" ;;
  esac
}

platform_symbols() {
  case "$1" in
    aarch64-apple-ios | aarch64-apple-ios-sim) echo _exports_audiounit ;;
    aarch64-apple-darwin) echo _exports_coreaudio ;;
    *) die "no platform symbols are known for target $1" ;;
  esac
}

mebibytes() {
  awk -v bytes="$(stat -f %z "$1")" 'BEGIN { printf "%.1f MiB", bytes / 1048576 }'
}

require_tools() {
  local tool
  for tool in cargo rustup jq plutil git awk stat du; do
    command -v "$tool" >/dev/null || die "$tool is not installed"
  done
  for tool in xcodebuild lipo otool nm clang strip; do
    xcrun --find "$tool" >/dev/null || die "xcrun cannot find $tool; install Xcode and point DEVELOPER_DIR or xcode-select at it"
  done
  local target sdk
  for target in "${targets[@]}"; do
    sdk="$(sdk_for "$target")"
    xcrun --sdk "$sdk" --show-sdk-path >/dev/null || die "the $sdk SDK is missing; install Xcode with the iOS platform"
  done
}

require_known_exception() {
  case "${!private_exception:-}" in
    "" | 1) ;;
    *) die "$private_exception must be 1 or unset" ;;
  esac
}

warn() {
  echo "ios-core: WARNING: $*" >&2
  if [ "${GITHUB_ACTIONS:-}" = true ]; then
    echo "::warning title=ios-core::$*"
  fi
}

check_private_imports() {
  local probe imports private=""
  for probe in "$@"; do
    imports="$(xcrun nm -u "$probe")" || die "nm could not list the imports of $probe"
    if grep -F "$private_symbol" <<<"$imports" >&2; then
      private="$private $(basename "$probe")"
    fi
  done
  if [ -z "$private" ]; then
    [ -z "${!private_exception:-}" ] || warn "$private_exception is set, but no probe imports $private_symbol; remove the exception"
    return
  fi
  [ "${!private_exception:-}" = 1 ] || die "the private API $private_symbol is imported by:$private (set $private_exception=1 only until SRV lookup on iOS no longer uses it)"
  warn "the private API $private_symbol is imported by:$private; accepted only because $private_exception=1"
}

require_ignored_outputs() {
  git -C "$repo" check-ignore -q "$output/Info.plist" || die "$output is not ignored by git; refusing to write build artifacts there"
  git -C "$repo" check-ignore -q "$bindings" || die "$bindings is not ignored by git; refusing to write generated code there"
}

target_dir() {
  cargo metadata --manifest-path "$repo/Cargo.toml" --format-version 1 --no-deps | jq -r '.target_directory'
}

build_slice() {
  local target="$1" kinds="staticlib"
  rustup target add "$target" >&2
  if [ "$target" = "$host_target" ]; then
    kinds="staticlib,cdylib"
  fi
  cargo rustc --manifest-path "$repo/Cargo.toml" -p hail-ffi --lib --release --locked \
    --target "$target" --crate-type "$kinds" >&2
}

verify_slice() {
  local lib="$1" target="$2" archs platforms symbols symbol
  archs="$(xcrun lipo -archs "$lib")"
  [ "$archs" = "arm64" ] || die "$lib has architectures '$archs', expected arm64"
  platforms="$(xcrun otool -l "$lib" | awk '$1 == "cmd" && $2 ~ /^LC_VERSION_MIN_/ { print $2 } $1 == "platform" { print $2 }' | sort -u | tr '\n' ' ')"
  grep -qxF "$platforms" <<<"$(expected_platforms "$target")" || die "$lib has platforms '$platforms', not the ones of $target"
  symbols="$(xcrun nm --no-llvm-bc -gU "$lib" | awk 'NF >= 3 { print $NF }' | sort -u)" || die "nm could not list the symbols of $lib"
  for symbol in "${common_symbols[@]}" $(platform_symbols "$target"); do
    grep -qxF "$symbol" <<<"$symbols" || die "$lib does not define $symbol"
  done
}

generate_bindings() {
  local dylib="$1" out="$stage/bindings" file
  mkdir -p "$out"
  (cd "$repo" && cargo run --manifest-path "$repo/Cargo.toml" -p hail-uniffi-bindgen --locked --quiet -- \
    generate --language swift --no-format --out-dir "$out" "$dylib") >&2
  for file in hail_ffi.swift "$module.h" "$module.modulemap"; do
    [ -s "$out/$file" ] || die "uniffi-bindgen did not write $file"
  done
  mkdir -p "$stage/headers/$module"
  cp "$out/$module.h" "$stage/headers/$module/$module.h"
  cp "$out/$module.modulemap" "$stage/headers/$module/module.modulemap"
}

probe_link() {
  local lib="$1" target="$2" sdk clang_target probe undefined=() symbol framework system_lib
  sdk="$(sdk_for "$target")"
  clang_target="$(clang_target_for "$target")"
  probe="$stage/probe-$target"
  printf 'int main(void) { return 0; }\n' >"$stage/probe.c"
  while IFS= read -r symbol; do
    undefined+=("-Wl,-u,$symbol")
  done < <(xcrun nm --no-llvm-bc -gU "$lib" | awk 'NF >= 3 && $NF ~ /^_uniffi_hail_ffi_/ { print $NF }' | sort -u)
  [ "${#undefined[@]}" -gt 0 ] || die "$lib exports no uniffi_hail_ffi symbols"
  local links=()
  for framework in "${frameworks[@]}"; do
    links+=(-framework "$framework")
  done
  for system_lib in "${system_libs[@]}"; do
    links+=("-l$system_lib")
  done
  xcrun --sdk "$sdk" clang -target "$clang_target" -Wl,-dead_strip "${undefined[@]}" \
    -o "$probe" "$stage/probe.c" "$lib" "${links[@]}" >&2 || die "the probe link for $target failed"
  xcrun strip -o "$probe.stripped" "$probe"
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
  local target build lib probe args=() probes=()
  require_known_exception
  require_tools
  require_ignored_outputs
  xcrun xcodebuild -version >&2
  trap cleanup EXIT
  stage="$(mktemp -d "${TMPDIR:-/tmp}/hail-ios-core.XXXXXX")"
  build="$(target_dir)"
  for target in "${targets[@]}"; do
    build_slice "$target"
    lib="$build/$target/release/libhail_ffi.a"
    [ -f "$lib" ] || die "cargo did not write $lib"
    mkdir -p "$stage/$target"
    cp "$lib" "$stage/$target/libhail_ffi.a"
    verify_slice "$stage/$target/libhail_ffi.a" "$target"
  done
  generate_bindings "$build/$host_target/release/libhail_ffi.dylib"
  for target in "${targets[@]}"; do
    args+=(-library "$stage/$target/libhail_ffi.a" -headers "$stage/headers")
  done
  xcrun xcodebuild -create-xcframework "${args[@]}" -output "$stage/$name.xcframework" >&2
  verify_xcframework "$stage/$name.xcframework"
  for target in aarch64-apple-ios aarch64-apple-ios-sim; do
    probe_link "$stage/$target/libhail_ffi.a" "$target"
    probes+=("$stage/probe-$target")
  done
  mkdir -p "$(dirname "$output")" "$(dirname "$bindings")"
  rm -rf "$output"
  mv "$stage/$name.xcframework" "$output"
  cp "$stage/bindings/hail_ffi.swift" "$bindings"
  echo "sizes:"
  for target in "${targets[@]}"; do
    echo "  libhail_ffi.a $target: $(mebibytes "$stage/$target/libhail_ffi.a")"
  done
  echo "  $name.xcframework: $(du -sh "$output" | awk '{ print $1 }')"
  for probe in "${probes[@]}"; do
    echo "  probe $(basename "$probe"): $(mebibytes "$probe"), stripped $(mebibytes "$probe.stripped")"
  done
  echo "$output"
  echo "$bindings"
  check_private_imports "${probes[@]}"
}

main "$@"
