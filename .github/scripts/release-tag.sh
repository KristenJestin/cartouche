#!/usr/bin/env bash
# The last word of `publish` (ci.yml) before it writes a release: the version computed must have the
# one shape its branch gives, `X.Y.Z-beta.N` on dev and `X.Y.Z` on main. Anything else exits 1 and
# nothing is published: a broken tools/version.sh must not publish `v0.3.0` from dev, which would
# then be the last release the versions count from.
#   .github/scripts/release-tag.sh <branch> <version>
set -euo pipefail

number='(0|[1-9][0-9]*)'
core="$number\.$number\.$number"
case "$1" in
  main) shape="^$core\$" ;;
  dev) shape="^$core-beta\.[1-9][0-9]*\$" ;;
  *) echo "::error::Only dev and main publish: nothing is published."; exit 1 ;;
esac
# The version is never printed: a line of it could be read as a command of the runner.
if ! [[ $2 =~ $shape ]]; then
  echo "::error::The version computed is not one $1 publishes: nothing is published."
  exit 1
fi
