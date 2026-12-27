#!/usr/bin/env bash
# Fetches the emulators pinned in tools/cores.txt into cores/<system>/, and refuses any library
# whose sha256 is not the pinned one. What is already there and right is not fetched again.
#   tools/fetch-cores.sh [system...]   this machine's system when none is named
# Needs curl and unzip.
set -euo pipefail
cd "$(dirname "$0")/.."

sha256() { # <file>
  if command -v sha256sum > /dev/null; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | cut -d' ' -f1
}

if [ $# -eq 0 ]; then
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) set -- linux-x86_64 ;;
    Darwin-arm64) set -- macos-arm64 ;;
    MINGW*-x86_64 | MSYS*-x86_64) set -- windows-x86_64 ;;
    *) echo "no core is pinned for $(uname -s) $(uname -m)" >&2; exit 1 ;;
  esac
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for system in "$@"; do
  # The name the program looks for: a library's usual one on each system.
  case "$system" in
    windows-*) prefix='' suffix=.dll ;;
    macos-*) prefix=lib suffix=.dylib ;;
    *) prefix=lib suffix=.so ;;
  esac
  found=
  while read -r kind on core sha address; do
    [ "$kind" = file ] && [ "$on" = "$system" ] || continue
    found=1
    library=cores/$system/$prefix${core}_libretro$suffix
    if [ -f "$library" ] && [ "$(sha256 "$library")" = "$sha" ]; then continue; fi

    curl -fsSL --retry 3 --max-time 300 -o "$tmp/zip" "$address" ||
      { echo "$core for $system: $address cannot be fetched" >&2; exit 1; }
    # One library per zip, in a folder or not.
    unzip -p "$tmp/zip" "*$suffix" > "$tmp/library" ||
      { echo "$core for $system: $address holds no $suffix file" >&2; exit 1; }
    got=$(sha256 "$tmp/library")
    if [ "$got" != "$sha" ]; then
      echo "$core for $system: $address no longer gives the pinned library, refused" >&2
      echo "  pinned: $sha" >&2
      echo "  given:  $got" >&2
      echo "  To take the new version, try it, then pin it in tools/cores.txt for every system." >&2
      exit 1
    fi
    mkdir -p "cores/$system"
    mv "$tmp/library" "$library"
    echo "$library"
  done < tools/cores.txt
  [ -n "$found" ] || { echo "no core is pinned for $system" >&2; exit 1; }
done
