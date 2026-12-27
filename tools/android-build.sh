#!/usr/bin/env bash
# Builds the Android app, both processors in one APK signed with a debug key, into target/apk, and
# checks that its libraries load on phones with 16 KB memory pages.
#   tools/android-build.sh
# Needs ANDROID_HOME with the versions below, the Rust targets aarch64-linux-android and
# x86_64-linux-android, a JDK and kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."

NDK=29.0.14206865
PLATFORM=36
BUILD_TOOLS=36.0.0
: "${ANDROID_HOME:?the Android SDK}"

# Rune's own packager, at the commit the app is pinned to.
rev=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
cli=target/rune-cli/$rev
if [ ! -x "$cli/bin/rune" ]; then
  # Its folder is removed first, so that a cache never piles up the older ones.
  rm -rf target/rune-cli
  cargo install --locked --git https://github.com/anomalyco/rune --rev "$rev" --root "$cli" \
    --target-dir target/rune-cli-build rune-cli
fi

out=target/apk
rm -rf "$out"
# --strip symbols: the packaged libraries lose their symbols, the ones in target/ keep them.
"$cli/bin/rune" android build --release -p cartouche-app --abi arm64-v8a,x86_64 --strip symbols \
  --ndk "$ANDROID_HOME/ndk/$NDK" --compile-sdk "$PLATFORM" --out-dir "$out"
apk=$(ls "$out"/*.apk)
tools/android-cores.sh "$apk" "$ANDROID_HOME/build-tools/$BUILD_TOOLS"

# 16 KB pages: the libraries aligned in the APK, and their segments aligned in each library.
"$ANDROID_HOME/build-tools/$BUILD_TOOLS/zipalign" -c -P 16 4 "$apk" ||
  { echo "$apk: a library is not aligned to 16 KB in the APK" >&2; exit 1; }
readelf=$(ls "$ANDROID_HOME/ndk/$NDK"/toolchains/llvm/prebuilt/*/bin/llvm-readelf)
libs=$(mktemp -d)
trap 'rm -rf "$libs"' EXIT
unzip -q "$apk" 'lib/*' -d "$libs"
for abi in arm64-v8a x86_64; do
  lib=$libs/lib/$abi/libcartouche_app.so
  [ -f "$lib" ] || { echo "$apk: no library for $abi" >&2; exit 1; }
  for align in $("$readelf" -lW "$lib" | awk '$1 == "LOAD" { print $NF }'); do
    [ $((align)) -ge 16384 ] || { echo "$abi: a segment is aligned to $align, not 16 KB" >&2; exit 1; }
  done
done
echo "$apk: $(du -h "$apk" | cut -f1), arm64-v8a and x86_64, aligned to 16 KB"
