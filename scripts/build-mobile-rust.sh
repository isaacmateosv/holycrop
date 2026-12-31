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
    # Xcode exports its SDK and puts its raw compilers first in PATH, which breaks crates that
    # also build tools for the Mac. Start again with a clean environment.
    if [ -z "${HOLYCROP_CLEAN_ENV:-}" ]; then
      exec env -i HOLYCROP_CLEAN_ENV=1 HOME="$HOME" TMPDIR="${TMPDIR:-/tmp}" \
        PATH="${CARGO_HOME:-$HOME/.cargo}/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
        IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}" \
        CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}" \
        "$root/scripts/$(basename "$0")" "$@"
    fi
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
    # Google Play requires 16 KB pages.
    export "CARGO_TARGET_${env_name}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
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
  case "$target" in
    *-linux-android)
      # ONNX Runtime is C++: ship the NDK's runtime next to the engine, and drop debug symbols.
      cp "$tools/../sysroot/usr/lib/$target/libc++_shared.so" "$(dirname "$output")/"
      "$tools/llvm-strip" --strip-debug "$output"
      ;;
  esac
fi
