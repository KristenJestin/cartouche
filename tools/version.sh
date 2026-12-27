#!/usr/bin/env bash
# The version a build gets, computed from the commits since the last release, never typed
# (docs/releases.md):
#   tools/version.sh stable [--at <rev>]  X.Y.Z; exits 3, printing nothing, when nothing was
#                                         committed since the release
#   tools/version.sh beta [--at <rev>]    X.Y.Z-beta.N
#   tools/version.sh base                 <tag> <commit> the versions count from
# `--at` is the commit to compute for, HEAD by default. The last release is the highest tag
# `vX.Y.Z`: any other tag (a beta's, the emulators' `cores-1`) is not a release. In 0.x a `feat` and
# a breaking change (`!` or a `BREAKING CHANGE:` footer) move the minor, anything else the patch;
# from 1.0 a breaking change moves the major. A `Release-As: X.Y.Z` footer sets the next version when
# it is above the computed one, and is refused when it is below or not X.Y.Z; only the newest counts,
# so that a later commit can correct a wrong one. N counts the commits. A beta whose tag is already
# published for another commit exits 1: nothing is published twice.
#
# Taken from Bobine's tools/version.sh, without its alphas.
set -euo pipefail

channel=${1:-}
case "$channel" in stable | beta | base) ;; *)
  echo "version.sh: the channel is stable or beta" >&2
  exit 2
  ;;
esac
shift
at=HEAD
if [ "${1:-}" = --at ]; then
  at=${2:?version.sh: --at needs a commit}
  shift 2
fi
[ $# -eq 0 ] || { echo "version.sh: unknown argument $1" >&2; exit 2; }
at=$(git rev-parse --verify "$at^{commit}")

# The highest stable tag, compared as versions: a pre-release (`v0.2.1-beta.25`) never counts.
base=$(git tag --list 'v*' | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1 || true)
since=
if [ -n "$base" ]; then since=$(git rev-parse --verify "$base^{commit}"); fi

if [ "$channel" = base ]; then
  if [ -n "$base" ]; then echo "$base $since"; fi
  exit 0
fi
range=$at
if [ -n "$since" ]; then range="$since..$at"; fi
count=$(git rev-list --count --first-parent "$range")
if [ "$channel" = stable ] && [ "$count" -eq 0 ]; then
  echo "version.sh: nothing to release since ${base:-the first commit}" >&2
  exit 3
fi
IFS=. read -r major minor patch <<<"${base#v}"
major=${major:-0} minor=${minor:-0} patch=${patch:-0}

BREAKING='^[a-z]+(\([a-z0-9-]+\))?!: '
RELEASE_AS='^Release-As:[[:space:]]*(.*[^[:space:]])?[[:space:]]*$'
SEMVER='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
FOOTER=$'(^|\n)BREAKING[ -]CHANGE: '
FEATURE='^feat(\([a-z0-9-]+\))?: '
FIX='^(fix|perf)(\([a-z0-9-]+\))?: '
# First parents only: what a merge brings through its second parent is another line's, and the
# merge is one commit of this one.
# 3 a breaking change, 2 a feature, 1 a fix, 0 nothing that bumps.
bump=0
requested='' requested_by=''
while IFS= read -r -d '' record; do
  commit=${record%%$'\n'*}
  message=${record#*$'\n'}
  subject=${message%%$'\n'*}
  level=0
  if [[ $subject =~ $BREAKING ]] || [[ $message =~ $FOOTER ]]; then
    level=3
  elif [[ $subject =~ $FEATURE ]]; then
    level=2
  elif [[ $subject =~ $FIX ]]; then
    level=1
  fi
  if [ "$level" -gt "$bump" ]; then bump=$level; fi
  # The log is newest first: the first commit with a Release-As line holds the one that counts
  # (its last line, if it has several), and older ones are replaced.
  while IFS= read -r line; do
    if [[ $line =~ $RELEASE_AS ]] && [[ -z $requested_by || $requested_by == "$commit" ]]; then
      requested=${BASH_REMATCH[1]}
      requested_by=$commit
    fi
  done <<<"$message"
done < <(git log -z --first-parent --no-merges --format=%H%n%B "$range")

# Before 1.0 a breaking change moves the minor, as a feature does.
if [ "$major" -eq 0 ] && [ "$bump" -eq 3 ]; then bump=2; fi
case "$bump" in
  3) major=$((major + 1)) minor=0 patch=0 ;;
  2) minor=$((minor + 1)) patch=0 ;;
  *) patch=$((patch + 1)) ;;
esac
next="$major.$minor.$patch"

# The requested version wins when it is above (or as high as) the computed one.
if [ -n "$requested_by" ]; then
  if ! [[ $requested =~ $SEMVER ]]; then
    echo "version.sh: commit $requested_by says Release-As: '$requested', which is not X.Y.Z" >&2
    exit 1
  fi
  if [ "$(printf '%s\n%s\n' "$requested" "$next" | sort -V | head -n 1)" != "$next" ]; then
    echo "version.sh: commit $requested_by says Release-As: $requested, below the computed $next" >&2
    exit 1
  fi
  next=$requested
fi

case "$channel" in
  stable) echo "$next" ;;
  beta)
    # A tag is never reused (releases are immutable): a beta named like one published for another
    # commit would be skipped by `publish`, silently. It happens when a `Release-As` went below the
    # version of betas already published and a release at the lower one restarted the count. The
    # wrong value itself stays correctable, so it is the beta that is refused, with the way out: a
    # later commit's `Release-As` above the published one.
    published=$(git rev-parse --verify --quiet "refs/tags/v$next-beta.$count^{commit}" || true)
    if [ -n "$published" ] && [ "$published" != "$at" ]; then
      echo "version.sh: v$next-beta.$count is already published for another commit: a Release-As went below it. Say a Release-As above $next in a later commit (docs/releases.md)" >&2
      exit 1
    fi
    echo "$next-beta.$count"
    ;;
esac
