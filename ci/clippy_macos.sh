#!/bin/sh
# clippy on hubba's macOS code, from Linux: finds what doesn't compile there without a Mac.
#   ci/clippy_macos.sh        (needs: rustup target add aarch64-apple-darwin)
#
# Apple's headers only exist on a Mac, so the C and Objective-C files of a few crates can't
# be compiled here. Nothing is linked or run, so they don't have to be: a stand-in compiler
# makes empty files instead. That is why this has a target folder of its own.
set -eu
cd "$(dirname "$0")/.."
tools="$(mktemp -d)"
# (aws-lc-sys tries the compiler out in the current folder and leaves a file there.)
trap 'rm -rf "$tools" .intentionally-empty-file.o' EXIT

cat > "$tools/cc" <<'CC'
#!/bin/sh
for arg in "$@"; do
  # Only asking what the compiler is: let a real one answer.
  if [ "$arg" = -E ]; then exec cc "$@"; fi
done
while [ $# -gt 0 ]; do
  if [ "$1" = -o ]; then : > "$2"; fi
  shift
done
CC
cat > "$tools/ar" <<'AR'
#!/bin/sh
for arg in "$@"; do
  case "$arg" in *.a) : > "$arg" ;; esac
done
AR
chmod +x "$tools/cc" "$tools/ar"

export CC_aarch64_apple_darwin="$tools/cc" CXX_aarch64_apple_darwin="$tools/cc"
export AR_aarch64_apple_darwin="$tools/ar" RANLIB_aarch64_apple_darwin=true
export AWS_LC_SYS_CMAKE_BUILDER=0 SDKROOT=/
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}/clippy-macos"
cargo clippy --target aarch64-apple-darwin --workspace --all-targets -- -D warnings
