#!/usr/bin/env bash
# Tests tools/apt-install.sh with a made-up apt-get, apt-cache and sudo: no package is fetched and
# nothing of the machine is changed.
#   tools/test-apt-install.sh            every scenario
#   tools/test-apt-install.sh <name>...  those scenarios only
# shellcheck disable=SC2329
set -uo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d) || exit 1
trap 'rm -rf "${work:?}"' EXIT

failures=0
current=
fail() {
  echo "FAIL: $current: $*" >&2
  failures=$((failures + 1))
}
expect() { [ "$2" = "$3" ] || fail "$1: wanted '$2', got '$3'"; }
expect_in() { [[ $3 == *"$2"* ]] || fail "$1: '$2' is not in: $3"; }

# A fresh folder, made the current one, with the fakes. apt-get writes each call to `calls`
# (update, download or install), and never answers one that has a `hang-<call>` file left: the
# file holds how many times it still does.
fakes() {
  dir=$(mktemp -d "$work/run.XXXXXX")
  cd "$dir" || exit 1
  mkdir bin
  cat >bin/apt-get <<'FAKE'
#!/usr/bin/env bash
dir=$(dirname "$0")/..
case " $* " in
  *" update "*) call=update ;;
  *" --download-only "*) call=download ;;
  *" install "*) call=install ;;
  *) exit 2 ;;
esac
echo "$call" >>"$dir/calls"
printf '%s\n' "$*" >>"$dir/args"
left=$(cat "$dir/hang-$call" 2>/dev/null || echo 0)
if [ "$left" -gt 0 ]; then
  echo $((left - 1)) >"$dir/hang-$call"
  sleep 60
fi
FAKE
  printf '#!/bin/sh\necho "http://archive.ubuntu.com/ubuntu"\n' >bin/apt-cache
  printf '#!/bin/sh\nexec "$@"\n' >bin/sudo
  chmod 755 bin/*
}

# Runs the script with one-second limits, given 30 s so that a hang fails the test instead of it.
install() {
  said=$(PATH="$PWD/bin:$PATH" APT_INSTALL_WAIT=0 APT_INSTALL_UPDATE_LIMIT=1 APT_INSTALL_DOWNLOAD_LIMIT=1 \
    timeout 30 "$root/tools/apt-install.sh" "$@" 2>&1)
  status=$?
}
calls() { tr '\n' ' ' <calls; }

a_mirror_that_never_answers_ends_in_a_new_try() {
  fakes
  echo 1 >hang-download
  install weston
  expect "it installs: $said" 0 "$status"
  expect "a new update and download, then the install" "update download update download install " "$(calls)"
  expect_in "it says why" "no answer in 1s" "$said"
}

an_update_that_never_answers_ends_in_a_new_try() {
  fakes
  echo 1 >hang-update
  install weston
  expect "it installs: $said" 0 "$status"
  expect "the update again" "update update download install " "$(calls)"
}

a_mirror_silent_on_every_try_fails_and_nothing_is_installed() {
  fakes
  echo 3 >hang-download
  install weston
  expect "it fails: $said" 1 "$status"
  expect "three tries, dpkg never started" "update download update download update download " "$(calls)"
}

the_install_reaches_no_mirror_and_keeps_the_options_of_the_caller() {
  fakes
  install --no-install-recommends weston
  expect "it installs: $said" 0 "$status"
  expect_in "a silent connection is given up" "Acquire::http::Timeout=30" "$(sed -n 2p args)"
  expect_in "the download has the options" "--download-only --no-install-recommends weston" "$(sed -n 2p args)"
  expect_in "the install has them, and fetches nothing" "--no-download --no-install-recommends weston" "$(sed -n 3p args)"
}

the_script_passes_shellcheck() {
  command -v shellcheck >/dev/null || { echo "skipped: no shellcheck here" >&2; return; }
  shellcheck "$root/tools/apt-install.sh" "$root/tools/test-apt-install.sh" || fail "shellcheck"
}

scenarios=("$@")
if [ ${#scenarios[@]} -eq 0 ]; then
  mapfile -t scenarios < <(declare -F | awk '{print $3}' | grep -E '^(a|an|the)_')
fi
for current in "${scenarios[@]}"; do
  before=$failures
  "$current"
  [ "$failures" -ne "$before" ] || echo "ok: $current"
done
[ "$failures" -eq 0 ] || { echo "$failures failure(s)" >&2; exit 1; }
