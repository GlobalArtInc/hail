#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/hail-ios-xcframework-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
failures=0

write_stubs() {
  local bin="$1"
  mkdir -p "$bin"
  cat >"$bin/rustup" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF
  cat >"$bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
target=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--target" ]; then target="$2"; fi
  shift
done
touch "$HAIL_STUB_ROOT/cargo-called"
out="$HAIL_STUB_ROOT/out/$target"
mkdir -p "$out/baresip/build" "$out/re/lib" "$out/re/include/re" "$out/opus/lib" "$out/g722" "$out/shim" "$out/openssl/lib"
echo "$target _baresip_init _mod_table _exports_audiounit" >"$out/baresip/build/libbaresip.a"
echo "$target _re_main" >"$out/re/lib/libre.a"
echo "$target" >"$out/re/include/re/re.h"
echo "$target _opus_encoder_create" >"$out/opus/lib/libopus.a"
echo "$target _g722_encoder_new" >"$out/g722/libg722.a"
echo "$target _hail_sip_tmr_layout" >"$out/shim/libhail_sip_shim.a"
echo "$target _SSL_CTX_new" >"$out/openssl/lib/libssl.a"
echo "$target _EVP_sha256" >"$out/openssl/lib/libcrypto.a"
printf '{"reason":"build-script-executed","package_id":"openssl-sys","linked_libs":["static=ssl","static=crypto"],"linked_paths":["native=%s"]}\n' "$out/openssl/lib"
printf '{"reason":"build-script-executed","package_id":"hail-sip-sys","linked_libs":["static=hail_sip_shim","static=baresip","static=re","static=opus","static=g722","framework=CoreAudio"],"linked_paths":["native=%s","native=%s","native=%s","native=%s","native=%s"]}\n' \
  "$out/shim" "$out/baresip/build" "$out/re/lib" "$out/opus/lib" "$out/g722"
EOF
  cat >"$bin/xcrun" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [ "$1" = "--find" ]; then echo "/stub/$2"; exit 0; fi
if [ "$1" = "--sdk" ]; then
  case " ${HAIL_STUB_MISSING_SDKS:-} " in
    *" $2 "*) echo "xcrun: error: SDK \"$2\" cannot be located" >&2; exit 1 ;;
  esac
  shift 2
  if [ "$1" = "--show-sdk-path" ]; then echo "/stub/sdk"; exit 0; fi
fi
tool="$1"
shift
slice_id() {
  if grep -q "ios-sim" "$1"; then echo ios-arm64-simulator; else echo ios-arm64; fi
}
case "$tool" in
  libtool)
    out=""
    inputs=()
    while [ $# -gt 0 ]; do
      case "$1" in
        -o) out="$2"; shift 2 ;;
        -*) shift ;;
        *) inputs+=("$1"); shift ;;
      esac
    done
    cat "${inputs[@]}" >"$out" ;;
  lipo) echo "${HAIL_STUB_ARCHS:-arm64}" ;;
  otool)
    if [ "$(slice_id "$2")" = ios-arm64-simulator ]; then platform=7; else platform=2; fi
    printf '      cmd LC_BUILD_VERSION\n platform %s\n' "${HAIL_STUB_PLATFORM:-$platform}" ;;
  nm) grep -o '_[A-Za-z0-9_]*' "$2" | sort -u | grep -vxF "${HAIL_STUB_DROP_SYMBOL:-}" | sed 's/^/0000000000000000 T /' ;;
  xcodebuild)
    output=""
    libraries=()
    while [ $# -gt 0 ]; do
      case "$1" in
        -library) libraries+=("$2"); shift 2 ;;
        -headers) shift 2 ;;
        -output) output="$2"; shift 2 ;;
        *) shift ;;
      esac
    done
    mkdir -p "$output"
    entries=""
    for library in "${libraries[@]}"; do
      id="$(slice_id "$library")"
      if [ "$id" = "${HAIL_STUB_DROP_SLICE:-}" ]; then continue; fi
      mkdir -p "$output/$id"
      cp "$library" "$output/$id/"
      variant=""
      if [ "$id" = ios-arm64-simulator ]; then variant="<key>SupportedPlatformVariant</key><string>simulator</string>"; fi
      entries="$entries<dict><key>LibraryIdentifier</key><string>$id</string><key>LibraryPath</key><string>$(basename "$library")</string><key>SupportedArchitectures</key><array><string>arm64</string></array><key>SupportedPlatform</key><string>ios</string>$variant</dict>"
    done
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict><key>AvailableLibraries</key><array>%s</array><key>CFBundlePackageType</key><string>XFWK</string></dict></plist>\n' "$entries" >"$output/Info.plist" ;;
  *) echo "xcrun stub: unexpected tool $tool" >&2; exit 1 ;;
esac
EOF
  chmod +x "$bin/rustup" "$bin/cargo" "$bin/xcrun"
}

new_repo() {
  local root="$1"
  mkdir -p "$root/repo/scripts" "$root/repo/third_party/baresip/include"
  cp "$repo/.gitignore" "$root/repo/.gitignore"
  cp "$repo/scripts/ios-xcframework.sh" "$root/repo/scripts/"
  echo "baresip" >"$root/repo/third_party/baresip/include/baresip.h"
  git -C "$root/repo" init -q
  git -C "$root/repo" add -A
  git -C "$root/repo" -c user.name=test -c user.email=test@example.invalid -c commit.gpgsign=false commit -qm init
  write_stubs "$root/bin"
}

run_script() {
  local root="$1"
  shift
  env PATH="$root/bin:$PATH" HAIL_STUB_ROOT="$root" TMPDIR="$root" "$@" \
    bash "$root/repo/scripts/ios-xcframework.sh" >"$root/stdout" 2>"$root/stderr"
}

fail() {
  echo "FAIL $1: $2" >&2
  failures=$((failures + 1))
}

test_builds_both_slices_into_an_ignored_directory() {
  local root="$work/both" framework
  new_repo "$root"
  run_script "$root" || { fail both "script exited non-zero: $(tail -n 3 "$root/stderr")"; return; }
  framework="$root/repo/spikes/ios-callkit/Frameworks/HailBaresip.xcframework"
  [ -f "$framework/ios-arm64/libHailBaresip.a" ] || fail both "device slice is missing"
  [ -f "$framework/ios-arm64-simulator/libHailBaresip.a" ] || fail both "simulator slice is missing"
  [ -z "$(git -C "$root/repo" status --porcelain)" ] || fail both "artifacts show up in git status"
}

test_missing_simulator_sdk_fails() {
  local root="$work/missing-sdk"
  new_repo "$root"
  if run_script "$root" HAIL_STUB_MISSING_SDKS=iphonesimulator; then
    fail missing-sdk "script exited 0 without the simulator SDK"
  fi
  grep -q "iphonesimulator" "$root/stderr" || fail missing-sdk "error does not name the missing SDK"
  [ ! -e "$root/repo/spikes/ios-callkit/Frameworks/HailBaresip.xcframework" ] || fail missing-sdk "an xcframework was written"
}

test_incomplete_xcframework_fails() {
  local root="$work/incomplete"
  new_repo "$root"
  if run_script "$root" HAIL_STUB_DROP_SLICE=ios-arm64-simulator; then
    fail incomplete "script exited 0 for an xcframework without the simulator slice"
  fi
  [ ! -e "$root/repo/spikes/ios-callkit/Frameworks/HailBaresip.xcframework" ] || fail incomplete "an incomplete xcframework was written"
}

expect_rejected_slice() {
  local name="$1" message="$2" root="$work/$1"
  shift 2
  new_repo "$root"
  if run_script "$root" "$@"; then
    fail "$name" "script exited 0 for $*"
  fi
  awk -v m="$message" 'length($0) >= length(m) && substr($0, length($0) - length(m) + 1) == m { found = 1 } END { exit !found }' "$root/stderr" ||
    fail "$name" "no error line ends with '$message': $(tail -n 1 "$root/stderr")"
  [ ! -e "$root/repo/spikes/ios-callkit/Frameworks/HailBaresip.xcframework" ] || fail "$name" "an xcframework was written"
}

test_wrong_architecture_fails() {
  expect_rejected_slice wrong-arch "has architectures 'arm64 x86_64', expected arm64" HAIL_STUB_ARCHS="arm64 x86_64"
}

test_simulator_slice_with_the_device_platform_fails() {
  expect_rejected_slice wrong-platform "has platforms '2 ', not the ones of aarch64-apple-ios-sim" HAIL_STUB_PLATFORM=2
}

test_device_slice_with_the_catalyst_platform_fails() {
  expect_rejected_slice catalyst-platform "has platforms '6 ', not the ones of aarch64-apple-ios" HAIL_STUB_PLATFORM=6
}

test_each_missing_required_symbol_fails() {
  local symbol
  for symbol in _baresip_init _mod_table _exports_audiounit _re_main _SSL_CTX_new _opus_encoder_create _g722_encoder_new; do
    expect_rejected_slice "missing$symbol" "does not define $symbol" HAIL_STUB_DROP_SYMBOL="$symbol"
  done
}

test_refuses_output_that_git_tracks() {
  local root="$work/unignored"
  new_repo "$root"
  if run_script "$root" HAIL_IOS_XCFRAMEWORK_DIR="$root/repo/spikes/ios-callkit/Vendored"; then
    fail unignored "script exited 0 for an output directory git does not ignore"
  fi
  [ ! -e "$root/cargo-called" ] || fail unignored "cargo ran before the output directory was checked"
  [ ! -e "$root/repo/spikes/ios-callkit/Vendored" ] || fail unignored "the output directory was created"
}

test_builds_both_slices_into_an_ignored_directory
test_missing_simulator_sdk_fails
test_incomplete_xcframework_fails
test_wrong_architecture_fails
test_simulator_slice_with_the_device_platform_fails
test_device_slice_with_the_catalyst_platform_fails
test_each_missing_required_symbol_fails
test_refuses_output_that_git_tracks

if [ "$failures" -ne 0 ]; then
  echo "$failures check(s) failed" >&2
  exit 1
fi
echo "ios-xcframework: all checks passed"
