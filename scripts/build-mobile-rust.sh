#!/usr/bin/env bash
# Builds crates/holycrop-mobile for a phone target. Xcode and Gradle call this; you rarely need to.
#
#   scripts/build-mobile-rust.sh <rust-target> <debug|release> [output-file]
#
# Android targets need ANDROID_NDK_HOME (Gradle passes it).
set -euo pipefail

target="$1"
profile="${2:-debug}"
output="${3:-}"
root="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

case "$target" in
  *-apple-ios*)
    # Xcode exports the iOS SDK for its own tools; host build scripts must not see it.
    unset SDKROOT LIBRARY_PATH CPATH
    export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"
    library=libholycrop_mobile.a
    ;;
  *-linux-android)
    : "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the Android NDK folder}"
    tools="$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)"
    clang="$tools/${target}${ANDROID_API:-28}-clang"
    env_name="$(echo "$target" | tr 'a-z-' 'A-Z_')"
    export "CARGO_TARGET_${env_name}_LINKER=$clang"
    export "CC_${target//-/_}=$clang"
    export "CXX_${target//-/_}=${clang}++"
    export "AR_${target//-/_}=$tools/llvm-ar"
    # Google Play requires 16 KB pages. The C++ runtime is linked in, so one .so is enough.
    export "CARGO_TARGET_${env_name}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-static-libstdc++"
    library=libholycrop_mobile.so
    ;;
  *)
    echo "unsupported target: $target" >&2
    exit 1
    ;;
esac

args=(build --package holycrop-mobile --lib --target "$target")
[ "$profile" = release ] && args+=(--release)
cd "$root"
cargo "${args[@]}"

if [ -n "$output" ]; then
  mkdir -p "$(dirname "$output")"
  cp "${CARGO_TARGET_DIR:-$root/target}/$target/$profile/$library" "$output"
fi
