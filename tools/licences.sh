#!/usr/bin/env bash
# Writes into a folder the licences of Cartouche and of the emulators it carries, with where the
# sources of each are.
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
} > "$out/README.txt"
