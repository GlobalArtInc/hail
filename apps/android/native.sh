set -eu
cd "$(dirname "$0")/../.."
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
bin=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
export PATH="$bin:$PATH" NM="$bin/llvm-nm"
export CC_aarch64_linux_android="$bin/aarch64-linux-android29-clang" CXX_aarch64_linux_android="$bin/aarch64-linux-android29-clang++" AR_aarch64_linux_android="$bin/llvm-ar" RANLIB_aarch64_linux_android="$bin/llvm-ranlib"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android" CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
export CMAKE_TOOLCHAIN_FILE_aarch64_linux_android="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" CMAKE_POLICY_VERSION_MINIMUM=3.5
cargo rustc -p hail-ffi --release --target aarch64-linux-android --crate-type cdylib
