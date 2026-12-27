#!/usr/bin/env bash
# Makes the published APK, for phones only, out of the one with both processors: the libraries of
# arm64-v8a stay, the others go, and it is aligned and signed again with the same debug key. So one
# build gives both APKs.
#   tools/android-phone-apk.sh <apk> <out apk> <Android build tools>
#   tools/android-phone-apk.sh --check <apk>    fails when the APK is not for arm64-v8a alone
set -euo pipefail

# The libraries' entries of an apk that are not of arm64-v8a. `lib/` is the folder of them all.
others() { # <apk>
  unzip -Z1 "$1" 'lib/*' | grep -vE '^lib/(arm64-v8a/.*)?$' || true
}

check() { # <apk>
  local other
  unzip -Z1 "$1" 'lib/arm64-v8a/*.so' >/dev/null 2>&1 || { echo "$1: no library for arm64-v8a" >&2; return 1; }
  other=$(others "$1")
  [ -z "$other" ] || { echo "$1: another processor than arm64-v8a is in it:" $other >&2; return 1; }
}

if [ "$1" = --check ]; then
  check "$2"
  exit
fi

apk=$(realpath "$1") out=$(realpath -m "$2") tools=$(realpath "$3")
cd "$(dirname "$0")/.."
key=$(realpath "${CARGO_TARGET_DIR:-target}/android/debug.keystore")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$apk" "$work/fewer.apk"
entries=$(others "$work/fewer.apk")
if [ -n "$entries" ]; then
  # shellcheck disable=SC2086
  zip -q -d "$work/fewer.apk" $entries
fi
mkdir -p "$(dirname "$out")"
"$tools/zipalign" -f -P 16 4 "$work/fewer.apk" "$work/aligned.apk"
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android --out "$out" "$work/aligned.apk"
rm -f "$out.idsig"
check "$out"
echo "$out: $(du -h "$out" | cut -f1), arm64-v8a only"
