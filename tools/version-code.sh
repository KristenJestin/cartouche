#!/usr/bin/env bash
# The Android app's versionCode for a version (docs/releases.md): a number that always rises with
# the version, so that a phone installs each build over the one before.
#   tools/version-code.sh 0.4.1-beta.12   ->   (0*10000 + 4*100 + 1) * 10000 + 3012 = 4013012
#
# (X*10000 + Y*100 + Z) * 10000 + slot. The slot orders the builds of one X.Y.Z: a beta (`-beta.N`)
# 3000+N, the release itself 9999. Android takes a code up to 2 100 000 000: Y and Z must stay below
# 100, and X below 21. Two betas with one code would be a beta no phone can tell from the other, so
# an N past 6998 is refused, never held.
set -euo pipefail
version=${1:?version-code.sh: the version is the argument}
number='(0|[1-9][0-9]*)'
if ! [[ $version =~ ^$number\.$number\.$number(-beta\.([1-9][0-9]*))?$ ]]; then
  echo "version-code.sh: $version is not a version (X.Y.Z or X.Y.Z-beta.N)" >&2
  exit 1
fi
major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]} count=${BASH_REMATCH[5]:-}
if [ "$major" -ge 21 ] || [ "$minor" -ge 100 ] || [ "$patch" -ge 100 ] || [ "${count:-0}" -gt 6998 ]; then
  echo "version-code.sh: $version does not fit a versionCode" >&2
  exit 1
fi
slot=9999
if [ -n "$count" ]; then slot=$((3000 + count)); fi
echo $(((major * 10000 + minor * 100 + patch) * 10000 + slot))
