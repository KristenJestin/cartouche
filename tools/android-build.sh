#!/usr/bin/env bash
# Builds the Android app and checks that its libraries load on phones with 16 KB memory pages. Both
# APKs are signed with a debug key: the one in target/apk holds both processors, for the emulators;
# the one in target/apk/phone holds arm64-v8a only, and is the one published.
#   tools/android-build.sh
# CARTOUCHE_VERSION is the version it says (tools/version.sh); without it, or with `0.0.0-local`, the
# app looks for no update.
# Needs ANDROID_HOME with the versions below, the Rust targets aarch64-linux-android and
# x86_64-linux-android, a JDK and kotlinc.
set -euo pipefail
cd "$(dirname "$0")/.."

NDK=29.0.14206865
PLATFORM=36
BUILD_TOOLS=36.0.0
: "${ANDROID_HOME:?the Android SDK}"

version=${CARTOUCHE_VERSION:-0.0.0-local}
code=1
if [ "$version" != 0.0.0-local ]; then code=$(tools/version-code.sh "$version"); fi

# Rune's own packager, at the commit the app is pinned to.
rev=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
cli=target/rune-cli/$rev
if [ ! -x "$cli/bin/rune" ]; then
  # Its folder is removed first, so that a cache never piles up the older ones.
  rm -rf target/rune-cli
  cargo install --locked --git https://github.com/anomalyco/rune --rev "$rev" --root "$cli" \
    --target-dir target/rune-cli-build rune-cli
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The version goes into a copy of the manifest: the committed one never changes.
sed -e "s/android:versionCode=\"[^\"]*\"/android:versionCode=\"$code\"/" \
  -e "s/android:versionName=\"[^\"]*\"/android:versionName=\"$version\"/" \
  crates/cartouche-app/android/AndroidManifest.xml > "$work/AndroidManifest.xml"

out=target/apk
rm -rf "$out"
# --strip symbols: the packaged libraries lose their symbols, the ones in target/ keep them.
"$cli/bin/rune" android build --release -p cartouche-app --abi arm64-v8a,x86_64 --strip symbols \
  --ndk "$ANDROID_HOME/ndk/$NDK" --compile-sdk "$PLATFORM" --out-dir "$out" \
  --android-manifest "$work/AndroidManifest.xml"
apk=$(realpath "$out"/*.apk)

badging=$("$ANDROID_HOME/build-tools/$BUILD_TOOLS/aapt2" dump badging "$apk")
case "$badging" in
  *"versionCode='$code' versionName='$version'"*) ;;
  *) echo "$apk: it does not say $version ($code)" >&2; exit 1 ;;
esac
case "$badging" in
  *"application: label='Cartouche' icon='res/"*) ;;
  *) echo "$apk: it declares no icon" >&2; exit 1 ;;
esac

# The licences travel with the emulators they are about. Added before the cores, whose script
# signs the APK again.
tools/licences.sh "$work/assets/licenses"
(cd "$work" && zip -q -r "$apk" assets)
tools/android-cores.sh "$apk" "$ANDROID_HOME/build-tools/$BUILD_TOOLS"

# 16 KB pages: the libraries aligned in the APK, and their segments aligned in each library.
"$ANDROID_HOME/build-tools/$BUILD_TOOLS/zipalign" -c -P 16 4 "$apk" ||
  { echo "$apk: a library is not aligned to 16 KB in the APK" >&2; exit 1; }
readelf=$(ls "$ANDROID_HOME/ndk/$NDK"/toolchains/llvm/prebuilt/*/bin/llvm-readelf)
libs=$work/libs
unzip -q "$apk" 'lib/*' -d "$libs"
for abi in arm64-v8a x86_64; do
  lib=$libs/lib/$abi/libcartouche_app.so
  [ -f "$lib" ] || { echo "$apk: no library for $abi" >&2; exit 1; }
  for align in $("$readelf" -lW "$lib" | awk '$1 == "LOAD" { print $NF }'); do
    [ $((align)) -ge 16384 ] || { echo "$abi: a segment is aligned to $align, not 16 KB" >&2; exit 1; }
  done
done
echo "$apk: $version ($code), $(du -h "$apk" | cut -f1), arm64-v8a and x86_64, aligned to 16 KB"

tools/android-phone-apk.sh "$apk" "$out/phone/$(basename "$apk")" "$ANDROID_HOME/build-tools/$BUILD_TOOLS"
