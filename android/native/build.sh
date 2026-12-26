#!/bin/sh
# Builds hubba's network service for Android and puts it where the app's build looks:
#   android/native/build.sh [arm64-v8a] [x86_64]     (no names: both)
# Needs Android's NDK (ANDROID_NDK_HOME) and `rustup target add aarch64-linux-android
# x86_64-linux-android`. x86_64 is for the emulator.
set -eu
cd "$(dirname "$0")"
ndk="${ANDROID_NDK_LATEST_HOME:-${ANDROID_NDK_HOME:?set it to the folder of the Android NDK}}"
bin="$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)"
export ANDROID_NDK_HOME="$ndk" ANDROID_NDK_ROOT="$ndk"
# Android 15 and later may load memory in pieces of 16 KB.
export RUSTFLAGS="${RUSTFLAGS:-} -Clink-arg=-Wl,-z,max-page-size=16384"
[ $# -gt 0 ] || set -- arm64-v8a x86_64
for abi in "$@"; do
  case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) echo "unknown: $abi"; exit 1 ;;
  esac
  name="$(echo "$target" | tr '-' '_')"
  # The oldest Android the app runs on (minSdk in app/build.gradle.kts).
  clang="$bin/${target}29-clang"
  env "CC_$name=$clang" "CXX_$name=$clang++" "AR_$name=$bin/llvm-ar" \
    "CARGO_TARGET_$(echo "$name" | tr '[:lower:]' '[:upper:]')_LINKER=$clang" \
    cargo build --release --locked --target "$target"
  mkdir -p "../app/src/main/jniLibs/$abi"
  cp "${CARGO_TARGET_DIR:-target}/$target/release/libhubba.so" "../app/src/main/jniLibs/$abi/"
done
