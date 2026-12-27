#!/usr/bin/env bash
# The betas to delete, among the tags read on the standard input, one a line: all but the last ten
# of each version, the oldest first, thirty at most in one go (GitHub refuses a burst of deletions;
# the rest goes next time). Only `vX.Y.Z-beta.N` is ever named: never a release, nor `cores-1`, which
# holds the emulators.
#   gh release list ... --jq '.[].tagName' | .github/scripts/old-betas.sh
set -euo pipefail
{ grep -E -x 'v[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+' || true; } |
  sed 's/-beta\./ /' | sort -k1,1V -k2,2n |
  awk -v keep=10 -v max=30 '
    { n[$1]++; tag[$1, n[$1]] = $1 "-beta." $2; if (n[$1] == 1) order[++versions] = $1 }
    END {
      for (v = 1; v <= versions; v++)
        for (i = 1; i <= n[order[v]] - keep && sent < max; i++) { print tag[order[v], i]; sent++ }
    }'
