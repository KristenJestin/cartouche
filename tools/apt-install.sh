#!/usr/bin/env bash
# Install system packages on a CI runner, the update and the install as one pair retried when
# the package index came back incomplete (a mirror out of sync, a fetch the update did not
# report): `E: Unable to locate package`, `has no installation candidate`. A new update each try,
# never the same install again. An update whose only errors are a third-party source's (the
# image's packages.microsoft.com refusing, 403 or no longer signed) goes on: every package comes
# from the Ubuntu archive, whose indexes that update fetched. Fails with apt's own output when the
# last try fails.
# A mirror that is slow or silent fails nothing by itself: the update and the download each have a
# time limit, and a try that reaches it is given up. The packages are downloaded first and installed
# from what arrived, so that only apt's fetching is ever killed, never dpkg.
#   tools/apt-install.sh [<apt-get option>...] <package>...
set -euo pipefail

[ "$#" -gt 0 ] || { echo "apt-install.sh: the packages to install" >&2; exit 2; }

tries=3
wait=${APT_INSTALL_WAIT:-10}
# Seconds. Three tries of both, with the waits, stay under 8 of the 20 minutes of a job.
update_limit=${APT_INSTALL_UPDATE_LIMIT:-60}
download_limit=${APT_INSTALL_DOWNLOAD_LIMIT:-90}

root=()
[ "$(id -u)" -eq 0 ] || root=(sudo)

options=(-o Acquire::Retries=3 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30)

apt() {
  "${root[@]}" apt-get "${options[@]}" "$@"
}

# apt given $1 seconds, then stopped with its download processes.
limited() {
  local limit=$1 status=0
  shift
  "${root[@]}" timeout -k 10 "$limit" apt-get "${options[@]}" "$@" || status=$?
  # 124: stopped by the limit; 137: it had to be killed.
  if [ "$status" -eq 124 ] || [ "$status" -eq 137 ]; then
    echo "apt-install.sh: apt-get $1: no answer in ${limit}s, given up" >&2
    return 124
  fi
  return "$status"
}

# Whether the errors of a failed update (its stderr, in $1) all name a source that is not an
# Ubuntu archive: at least one error, each with an address, none of the Ubuntu archive, apt's
# summary line aside.
third_party_only() {
  local errors
  errors=$(grep '^E: ' "$1" | grep -v '^E: Some index files failed to download' || true)
  [ -n "$errors" ] || return 1
  if grep -Evq 'https?://' <<<"$errors"; then return 1; fi
  if grep -Eq 'ubuntu\.com|mirror' <<<"$errors"; then return 1; fi
}

log=$(mktemp)
trap 'rm -f "$log"' EXIT

update() {
  local status=0
  # apt's stderr is still shown, and kept to read which source failed.
  { limited "$update_limit" update 2>&1 >&3 | tee "$log" >&2; } 3>&1 || status=$?
  [ "$status" -ne 0 ] || return 0
  # A stopped update has not said all its errors.
  if [ "$status" -ne 124 ] && third_party_only "$log"; then
    echo "apt-install.sh: the update failed on a source that is not an Ubuntu archive (above), which no package comes from: going on" >&2
    return 0
  fi
  return 1
}

for try in $(seq "$tries"); do
  if update; then
    # An image whose sources hold no Ubuntu archive (a runner image newer than the workflows
    # know) updates fine and then cannot locate a package: another try would say the same.
    if ! grep -Eq 'ubuntu\.com|mirror' < <(apt-cache policy); then
      echo "apt-install.sh: this runner's apt sources hold no Ubuntu archive (no archive.ubuntu.com, security.ubuntu.com or mirror line): the job runs on an image it was not written for, pin \`runs-on\` to one" >&2
      exit 1
    fi
    if limited "$download_limit" install -y --download-only "$@" && apt install -y --no-download "$@"; then
      exit 0
    fi
  fi
  if [ "$try" -lt "$tries" ]; then
    echo "apt-install.sh: try $try of $tries failed, trying again in ${wait}s" >&2
    sleep "$wait"
  fi
done
echo "apt-install.sh: $tries tries failed, apt's output is above" >&2
exit 1
