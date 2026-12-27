#!/usr/bin/env bash
# Adds the emulators to the debug APK that Rune's packager made, which only knows our own library,
# then aligns and signs it again with the same debug key.
#   tools/android-cores.sh <apk> <Android build tools>
set -euo pipefail
apk=$(realpath "$1") tools=$(realpath "$2")
cd "$(dirname "$0")/.."
key=${CARGO_TARGET_DIR:-target}/android/debug.keystore

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for abi in arm64-v8a x86_64; do
  tools/fetch-cores.sh "android-$abi"
  mkdir -p "$work/lib/$abi"
  # Only what is pinned: the folder may hold anything else.
  cores=$(awk -v on="android-$abi" '$1 == "file" && $2 == on { print $3 }' tools/cores.txt)
  for core in ${cores:?no core is pinned for "$abi"}; do
    library=cores/android-$abi/lib${core}_libretro.so
    # Phones with 16 KB memory pages refuse to load the others.
    for align in $(readelf -lW "$library" | awk '$1 == "LOAD" { print $NF }'); do
      [ $((align)) -ge 16384 ] || { echo "${library##*/} for $abi: a segment is aligned to $align, not 16 KB" >&2; exit 1; }
    done
    cp "$library" "$work/lib/$abi/"
  done
done
# Stored, not compressed: Android loads them from the APK itself.
(cd "$work" && zip -q -0 -r "$apk" lib)
"$tools/zipalign" -f -P 16 4 "$apk" "$work/aligned.apk"
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android --out "$apk" "$work/aligned.apk"
# apksigner leaves its v4 signature beside the APK, for a kind of install nobody does here.
rm -f "$apk.idsig"
