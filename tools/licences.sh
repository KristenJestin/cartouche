#!/usr/bin/env bash
# Writes into a folder the licences of Cartouche, of the emulators and of the fonts it carries, with
# where the sources of each are.
#   tools/licences.sh <folder>
set -euo pipefail
out=$1
mkdir -p "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")/.."

cp LICENSE "$out/AGPL-3.0.txt"
{
  echo "Cartouche is under the AGPL-3.0. Its sources: https://github.com/KristenJestin/cartouche"
  echo
  echo "The emulators inside keep their own licences:"
  while read -r kind core version licence sources; do
    [ "$kind" = core ] || continue
    # An emulator whose text is missing here must not ship.
    cp "licenses/$licence.txt" "$out/"
    echo "- $core $version, $licence. Its sources: $sources"
  done < tools/cores.txt
  echo
  echo "The fonts inside are under the SIL Open Font License 1.1:"
  for licence in crates/cartouche-app/fonts/*/OFL.txt; do
    name=$(basename "$(dirname "$licence")")
    cp "$licence" "$out/OFL-$name.txt"
    echo "- $(head -n 1 "$licence")"
  done
} > "$out/README.txt"
