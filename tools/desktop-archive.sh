#!/usr/bin/env bash
# Builds the desktop program of this machine's system and packs it with the emulators and the
# licences into target/archive/cartouche-<version>-<system>.tar.gz, or .zip on Windows.
#   tools/desktop-archive.sh <version>
set -euo pipefail
cd "$(dirname "$0")/.."
version=${1:?desktop-archive.sh: the version is the argument}

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) system=linux-x86_64 suffix='' ;;
  Darwin-arm64) system=macos-arm64 suffix='' ;;
  MINGW*-x86_64 | MSYS*-x86_64) system=windows-x86_64 suffix=.exe ;;
  *) echo "Cartouche has no build for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac

# The version it says it is, and looks for newer ones from.
CARTOUCHE_VERSION=$version cargo build --release --locked -p cartouche-app --bin cartouche
tools/fetch-cores.sh "$system"

name=cartouche-$version-$system
rm -rf target/archive
stage=target/archive-stage/$name
rm -rf target/archive-stage
mkdir -p target/archive "$stage/cores"
cp "${CARGO_TARGET_DIR:-target}/release/cartouche$suffix" "$stage/"
cp "cores/$system/"* "$stage/cores/"
tools/licences.sh "$stage/licenses"
# The entry of the applications menu and its icon, which install.sh puts in place.
if [ "$system" = linux-x86_64 ]; then
  mkdir -p "$stage/share/applications" "$stage/share/icons/hicolor/scalable/apps"
  cp assets/linux/org.cartouche.app.desktop "$stage/share/applications/"
  cp assets/linux/org.cartouche.app.svg "$stage/share/icons/hicolor/scalable/apps/"
fi
# What is at the top of the archive: the app updates itself only where it finds its program, `cores`
# and `licenses` and nothing else (`OURS` in crates/cartouche-app/src/platform/folder.rs).
# Beside the program until there is a real package. Windows has its icon inside the program.
if [ "$system" = macos-arm64 ]; then cp assets/icon/cartouche.icns "$stage/"; fi
if [ "$system" = windows-x86_64 ]; then
  archive=$name.zip
  (cd target/archive-stage && 7z a -bso0 "../archive/$archive" "$name")
else
  archive=$name.tar.gz
  tar -C target/archive-stage -czf "target/archive/$archive" "$name"
fi
echo "target/archive/$archive: $(du -h "target/archive/$archive" | cut -f1)"
