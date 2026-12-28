#!/usr/bin/env bash
# Tests install.sh against a fake release server on this machine, with temporary homes. The
# archives are made by tools/desktop-archive.sh, with a shell script standing for the program and
# made-up bytes for the emulators. Nothing reaches GitHub, nothing outside a temporary folder.
#   tools/test-install.sh            every scenario
#   tools/test-install.sh <name>...  those scenarios only
# shellcheck disable=SC2329
set -uo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d) || exit 1
server=
trap '[ -z "$server" ] || kill "$server" 2>/dev/null; rm -rf "${work:?}"' EXIT

failures=0
current=
fail() {
  echo "FAIL: $current: $*" >&2
  failures=$((failures + 1))
}
expect() { [ "$2" = "$3" ] || fail "$1: wanted '$2', got '$3'"; }
expect_in() { [[ $3 == *"$2"* ]] || fail "$1: '$2' is not in: $3"; }
# check <what> <command...>: the command succeeds.
check() {
  local what=$1
  shift
  "$@" || fail "$what"
}

# --- the fake server ----------------------------------------------------------------------------

# Answers the API from www/api, serves the files, and cuts in half what has a `.cut` beside it.
mkdir -p "$work/server" "$work/www"
cat >"$work/server/server.py" <<'PY'
import http.server, os, sys
www, port_file = sys.argv[1], sys.argv[2]

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = self.path.split('?')[0].lstrip('/')
        if path == 'api/releases':
            path = 'api/releases/list'
        file = os.path.join(www, path)
        if not os.path.isfile(file):
            self.send_error(404)
            return
        with open(file, 'rb') as f:
            body = f.read()
        self.send_response(200)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body[:len(body) // 2] if os.path.exists(file + '.cut') else body)

httpd = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
with open(port_file + '.new', 'w') as f:
    f.write(str(httpd.server_address[1]))
os.rename(port_file + '.new', port_file)
httpd.serve_forever()
PY
python3 -I "$work/server/server.py" "$work/www" "$work/port" &
server=$!
for _ in $(seq 100); do [ -f "$work/port" ] && break; sleep 0.1; done
[ -f "$work/port" ] || { echo "the fake server did not start" >&2; exit 1; }
url=http://127.0.0.1:$(cat "$work/port")

# --- the archives, made as the CI makes them ----------------------------------------------------

# A copy of what desktop-archive.sh reads, where fetching the emulators and building are faked.
tree=$work/tree
mkdir -p "$tree/tools" "$tree/fakebin" "$tree/crates/cartouche-app"
cp "$root/tools/desktop-archive.sh" "$root/tools/licences.sh" "$root/tools/cores.txt" "$tree/tools/"
cp -R "$root/licenses" "$root/LICENSE" "$root/assets" "$tree/"
cp -R "$root/crates/cartouche-app/fonts" "$tree/crates/cartouche-app/"
cat >"$tree/tools/fetch-cores.sh" <<'SH'
#!/bin/sh
mkdir -p cores/linux-x86_64
for core in mgba melondsds; do echo "$CORE_OF" >cores/linux-x86_64/lib${core}_libretro.so; done
[ -z "${EXTRA_CORE:-}" ] || echo x >"cores/linux-x86_64/$EXTRA_CORE"
[ -z "${NO_CORE:-}" ] || rm "cores/linux-x86_64/lib${NO_CORE:?}_libretro.so"
SH
cat >"$tree/fakebin/cargo" <<'SH'
#!/bin/sh
# The program is told its version, or it would look for no newer one.
[ "$CARTOUCHE_VERSION" = "$CORE_OF" ] || exit 1
mkdir -p "$CARGO_TARGET_DIR/release"
# Starting it leaves a trace: the installer must never start it.
printf '#!/bin/sh\n# %s\ntouch "${STARTED:-/dev/null}"\n' "$CORE_OF" >"$CARGO_TARGET_DIR/release/cartouche"
chmod 755 "$CARGO_TARGET_DIR/release/cartouche"
SH
# shellcheck disable=SC2016 # the script written expands its own argument
printf '#!/bin/sh\ncase "$1" in -s) echo Linux ;; -m) echo x86_64 ;; esac\n' >"$tree/fakebin/uname"
chmod 755 "$tree/tools/fetch-cores.sh" "$tree/fakebin/"*

# pack <version> [extra core] [missing core]: the archive of a version, in the server's files.
pack() {
  rm -rf "${tree:?}/cores" "${tree:?}/target"
  (cd "$tree" && env PATH="$tree/fakebin:$PATH" CARGO_TARGET_DIR="$tree/target" CORE_OF="$1" \
    EXTRA_CORE="${2:-}" NO_CORE="${3:-}" tools/desktop-archive.sh "$1" >/dev/null) ||
    fail "desktop-archive.sh $1"
  mkdir -p "$work/www/download/v$1"
  cp "$tree/target/archive/cartouche-$1-linux-x86_64.tar.gz" "$work/www/download/v$1/"
}
archive_of() { echo "$work/www/download/v$1/cartouche-$1-linux-x86_64.tar.gz"; }

# release_json <tag>: what GitHub's API says of a release, in the order of its fields.
release_json() {
  local file name sum
  printf '{\n  "tag_name": "%s",\n  "name": "%s",\n  "draft": false,\n  "assets": [\n' "$1" "$1"
  if [ "$1" = cores-1 ]; then
    name=mgba-linux-x86_64.zip
    printf '    {"url": "x", "name": "%s", "digest": "sha256:00", "browser_download_url": "%s/download/cores-1/%s"}\n' \
      "$name" "$url" "$name"
  else
    file=$(archive_of "${1#v}")
    name=${file##*/}
    sum=$(sha256sum "$file" | cut -d' ' -f1)
    [ ! -e "$file.badsum" ] || sum=$(printf '0%.0s' {1..64})
    printf '    {\n      "url": "x",\n      "name": "%s",\n      "uploader": {\n        "login": "bot"\n      },\n      "digest": "sha256:%s",\n      "browser_download_url": "%s/download/%s/%s"\n    }\n' \
      "$name" "$sum" "$url" "$1" "$name"
  fi
  printf '  ],\n  "body": "Notes, with a comma."\n}\n'
}

# publish <tag>...: the releases there are, the newest first.
publish() {
  local tag latest=''
  rm -rf "${work:?}/www/api"
  mkdir -p "$work/www/api/releases/tags"
  {
    echo '['
    local separator=''
    for tag in "$@"; do
      printf '%s' "$separator"
      release_json "$tag"
      separator=,
    done
    echo ']'
  } >"$work/www/api/releases/list"
  for tag in "$@"; do
    release_json "$tag" >"$work/www/api/releases/tags/$tag"
    if [[ $tag =~ ^v[0-9.]+$ ]] && [ -z "$latest" ]; then latest=$tag; fi
  done
  [ -z "$latest" ] || release_json "$latest" >"$work/www/api/releases/latest"
}

# --- running it ---------------------------------------------------------------------------------

# A fresh temporary home, holding games and saves as Cartouche keeps them.
new_home() {
  home=$(mktemp -d "$work/home.XXXXXX")
  prefix=$home/.local
  lib=$prefix/lib/cartouche
  mkdir -p "$prefix/share/org.cartouche.app/library" "$home/.cache/org.cartouche.app"
  echo made-up >"$prefix/share/org.cartouche.app/library/a-save"
  echo made-up >"$home/.cache/org.cartouche.app/a-cover"
}
# run [<argument>...]: install.sh in that home; sets `status` and `out`.
run() {
  status=0
  out=$(env -u PREFIX HOME="$home" STARTED="$work/started" CARTOUCHE_RELEASES="$url/api" \
    CARTOUCHE_SOURCE="$url/raw" ${PREFIX_TO:+PREFIX="$PREFIX_TO"} PATH="${PATH_BEFORE:+$PATH_BEFORE:}$PATH" \
    sh "$root/install.sh" "$@" 2>&1) || status=$?
}
# Every file and link under the home, with what it holds.
snapshot() {
  (cd "$home" && find . \( -type f -o -type l \) | sort | while read -r file; do
    if [ -L "$file" ]; then echo "$file -> $(readlink "$file")"; else echo "$file $(sha256sum <"$file")"; fi
  done)
}
# The version whose emulators are installed, found as the program finds them: beside its real path.
installed_cores() { cat "$(dirname "$(readlink -f "$prefix/bin/cartouche")")/cores/libmgba_libretro.so"; }
installed_program() { sed -n 2p "$prefix/bin/cartouche" | cut -c3-; }

# --- the scenarios ------------------------------------------------------------------------------

# Scenario 1.
a_first_install_puts_every_file_in_its_place() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  run
  expect "it succeeds ($out)" 0 "$status"
  check "the program" test -x "$lib/cartouche"
  check "the link" test -L "$prefix/bin/cartouche"
  check "the licences" test -f "$lib/licenses/AGPL-3.0.txt"
  expect "the emulators, through the link" 0.1.0-beta.1 "$(installed_cores)"
  expect "the entry starts the link" "Exec=$prefix/bin/cartouche" \
    "$(grep '^Exec=' "$prefix/share/applications/org.cartouche.app.desktop")"
  check "the icon" cmp -s "$root/assets/linux/org.cartouche.app.svg" \
    "$prefix/share/icons/hicolor/scalable/apps/org.cartouche.app.svg"
  # The app updates itself only in a folder that holds these and nothing else.
  expect "nothing else in the folder" "cartouche cores licenses" "$(find "$lib" -mindepth 1 -maxdepth 1 -exec basename {} \; | sort | xargs)"
  check "nothing half made" test -z "$(find "$prefix" -mindepth 1 -name '.*')"
  expect_in "it says the version" "Cartouche 0.1.0-beta.1 is installed" "$out"
  expect_in "it says about the PATH" "$prefix/bin is not in your PATH" "$out"
  check "the program is never started" test ! -e "$work/started"
  PATH_BEFORE=$prefix/bin run
  [[ $out != *"not in your PATH"* ]] || fail "it warns of a PATH that holds the folder"
}

prefix_names_another_place() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  local place="$home/another place"
  PREFIX_TO=$place run
  expect "it succeeds ($out)" 0 "$status"
  check "there" test -x "$place/lib/cartouche/cartouche"
  check "not in ~/.local" test ! -e "$prefix/lib"
  expect "a path with a space is quoted" "Exec=\"$place/bin/cartouche\"" \
    "$(grep '^Exec=' "$place/share/applications/org.cartouche.app.desktop")"
  if command -v desktop-file-validate >/dev/null; then
    check "a valid entry" desktop-file-validate "$place/share/applications/org.cartouche.app.desktop"
  fi
}

# Scenario 2.
a_second_run_replaces_the_whole_folder() {
  pack 0.1.0-beta.1 an_old_file.so
  publish v0.1.0-beta.1
  new_home
  run
  pack 0.1.0-beta.2
  publish v0.1.0-beta.2 v0.1.0-beta.1
  run
  expect "it succeeds ($out)" 0 "$status"
  expect "the new program" 0.1.0-beta.2 "$(installed_program)"
  expect "the new emulators" 0.1.0-beta.2 "$(installed_cores)"
  check "no old file stays" test ! -e "$lib/cores/an_old_file.so"
  check "nothing beside the folder" test "$(ls -A "$prefix/lib")" = cartouche
}

a_running_cartouche_is_not_disturbed() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  run
  # A real program that keeps running: a shell in place of the fake one.
  cp "$(command -v bash)" "$lib/cartouche"
  "$lib/cartouche" -c 'while :; do sleep 0.2; done' &
  local running=$!
  run
  expect "it succeeds ($out)" 0 "$status"
  check "it still runs" kill -0 "$running"
  kill "$running"
  wait "$running" 2>/dev/null
}

# The layout of an install made by hand, which the script takes over.
an_install_by_hand_is_taken_over() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  mkdir -p "$lib/cores" "$prefix/bin" "$prefix/share/applications" "$prefix/share/icons/hicolor/48x48/apps"
  echo old >"$lib/cartouche"
  echo old >"$lib/cores/old.so"
  ln -s "$lib/cartouche" "$prefix/bin/cartouche"
  echo old >"$prefix/share/applications/org.cartouche.app.desktop"
  echo old >"$prefix/share/icons/hicolor/48x48/apps/org.cartouche.app.png"
  run
  expect "it succeeds ($out)" 0 "$status"
  expect "the new emulators" 0.1.0-beta.1 "$(installed_cores)"
  check "no old file" test ! -e "$lib/cores/old.so"
  check "the old icon does not hide the new one" test ! -e "$prefix/share/icons/hicolor/48x48/apps/org.cartouche.app.png"
}

an_archive_without_the_entry_takes_the_one_of_the_repository() {
  pack 0.1.0-beta.1
  # As beta 14 and before: no share/.
  mkdir -p "$work/bare"
  tar -xzf "$(archive_of 0.1.0-beta.1)" -C "$work/bare"
  rm -r "${work:?}/bare/cartouche-0.1.0-beta.1-linux-x86_64/share"
  tar -czf "$(archive_of 0.1.0-beta.1)" -C "$work/bare" cartouche-0.1.0-beta.1-linux-x86_64
  publish v0.1.0-beta.1
  new_home
  rm -rf "${work:?}/www/raw"
  run
  expect "without them nothing is installed ($out)" 1 "$status"
  check "nothing" test ! -e "$lib"
  mkdir -p "$work/www/raw/assets"
  cp -R "$root/assets/linux" "$work/www/raw/assets/"
  run
  expect "it succeeds ($out)" 0 "$status"
  check "the entry" test -f "$prefix/share/applications/org.cartouche.app.desktop"
  check "the icon" test -f "$prefix/share/icons/hicolor/scalable/apps/org.cartouche.app.svg"
}

# Scenario 3: the version installed stays, to the byte.
refused() { # <what> <said>
  local before
  before=$(snapshot)
  run
  expect "$1 fails ($out)" 1 "$status"
  expect_in "$1: it says why" "$2" "$out"
  expect "$1: nothing changed" "$before" "$(snapshot)"
}

a_bad_archive_installs_nothing() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  run
  local file
  file=$(archive_of 0.1.0-beta.2)

  pack 0.1.0-beta.2
  touch "$file.badsum"
  publish v0.1.0-beta.2
  refused "a wrong checksum" "is not the one GitHub gives"
  rm "${file:?}.badsum"

  publish v0.1.0-beta.2
  touch "$file.cut"
  refused "a cut download" "cannot download"
  rm "${file:?}.cut"

  pack 0.1.0-beta.2 '' melondsds
  publish v0.1.0-beta.2
  refused "an archive without an emulator" "lacks the emulator melondsds"

  pack 0.1.0-beta.2
  publish v0.1.0-beta.2
  sed -i '/"digest"/d' "$work/www/api/releases/list"
  refused "no checksum at all" "no SHA-256"
}

a_swap_that_fails_leaves_the_old_version() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  run
  pack 0.1.0-beta.2
  publish v0.1.0-beta.2
  local broken
  broken=$(mktemp -d "$work/bin.XXXXXX")
  printf '#!/bin/sh\ncase "$*" in *.cartouche.new.*) exit 1 ;; esac\nexec %s "$@"\n' "$(command -v mv)" >"$broken/mv"
  chmod 755 "$broken/mv"
  PATH_BEFORE=$broken refused "a rename that fails" "the version before stays"
  expect "the old emulators" 0.1.0-beta.1 "$(installed_cores)"
}

# Scenario 4.
the_newest_version_is_chosen() {
  pack 0.1.0-beta.9
  pack 0.1.0-beta.10
  publish cores-1 v0.1.0-beta.9 v0.1.0-beta.10
  new_home
  run
  expect "beta.10 is above beta.9, cores-1 is no version ($out)" 0.1.0-beta.10 "$(installed_program)"

  pack 0.1.0
  pack 0.2.0-beta.1
  publish cores-1 v0.2.0-beta.1 v0.1.0 v0.1.0-beta.10
  run
  expect "a stable release first ($out)" 0.1.0 "$(installed_program)"
  run --channel beta
  expect "the newest beta when asked ($out)" 0.2.0-beta.1 "$(installed_program)"
  run --channel stable
  expect "stable when asked ($out)" 0.1.0 "$(installed_program)"
  run --version 0.1.0-beta.10
  expect "a version when asked ($out)" 0.1.0-beta.10 "$(installed_program)"
  publish v0.1.0 v0.1.0-beta.10
  run --channel beta
  expect "a release is above its betas ($out)" 0.1.0 "$(installed_program)"

  run --version 9.9.9
  expect "a version that is not there" 1 "$status"
  run --version cores-1
  expect "not a version" 2 "$status"
  publish v0.2.0-beta.1
  run --channel stable
  expect "no stable release yet" 1 "$status"
  expect_in "it says so" "no stable release yet" "$out"
}

# Scenario 5.
uninstalling_leaves_the_games_and_saves() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  local before
  before=$(snapshot)
  run
  echo other >"$prefix/share/applications/other.desktop"
  run --uninstall
  expect "it succeeds ($out)" 0 "$status"
  rm "${prefix:?}/share/applications/other.desktop" || fail "another program's entry was removed"
  rm -f "${prefix:?}/share/applications/mimeinfo.cache" "${prefix:?}/share/applications/intent.cache"
  expect "only the games and saves are left" "$before" "$(snapshot)"
  check "the folder is gone" test ! -e "$lib"
}

what_the_script_did_not_make_is_left() {
  pack 0.1.0-beta.1
  publish v0.1.0-beta.1
  new_home
  mkdir -p "$lib" "$prefix/bin"
  echo mine >"$lib/notes"
  echo mine >"$prefix/bin/cartouche"
  refused "a file in the way" "did not make"
  rm "${prefix:?}/bin/cartouche"
  refused "a folder in the way" "something else"
  echo mine >"$prefix/bin/cartouche"
  run --uninstall
  check "the folder stays" test -f "$lib/notes"
  check "the file stays" test -f "$prefix/bin/cartouche"
}

another_system_is_told_where_to_look() {
  new_home
  local other
  other=$(mktemp -d "$work/bin.XXXXXX")
  # shellcheck disable=SC2016 # the same
  printf '#!/bin/sh\ncase "$1" in -s) echo Linux ;; -m) echo aarch64 ;; esac\n' >"$other/uname"
  chmod 755 "$other/uname"
  PATH_BEFORE=$other run
  expect "it fails" 1 "$status"
  expect_in "it says where to look" "github.com/KristenJestin/cartouche/releases" "$out"
}

the_scripts_and_the_entry_are_clean() {
  if command -v shellcheck >/dev/null; then
    check "shellcheck" shellcheck "$root/install.sh" "$root/tools/test-install.sh" "$root/tools/desktop-archive.sh"
  else
    [ -z "${CI:-}" ] || fail "no shellcheck on this runner"
    echo "skipped: no shellcheck"
  fi
  if command -v desktop-file-validate >/dev/null; then
    check "the entry" desktop-file-validate "$root/assets/linux/org.cartouche.app.desktop"
  else
    [ -z "${CI:-}" ] || fail "no desktop-file-validate on this runner"
    echo "skipped: no desktop-file-validate"
  fi
}

scenarios=(
  a_first_install_puts_every_file_in_its_place
  prefix_names_another_place
  a_second_run_replaces_the_whole_folder
  a_running_cartouche_is_not_disturbed
  an_install_by_hand_is_taken_over
  an_archive_without_the_entry_takes_the_one_of_the_repository
  a_bad_archive_installs_nothing
  a_swap_that_fails_leaves_the_old_version
  the_newest_version_is_chosen
  uninstalling_leaves_the_games_and_saves
  what_the_script_did_not_make_is_left
  another_system_is_told_where_to_look
  the_scripts_and_the_entry_are_clean
)
if [ $# -gt 0 ]; then scenarios=("$@"); fi
for current in "${scenarios[@]}"; do
  # A scenario runs in a subshell: its variables stay there, its failures are its status.
  # shellcheck disable=SC2030,SC2031
  if (
    failures=0
    "$current"
    exit "$failures"
  ); then
    echo "ok: $current"
  else
    echo "FAILED: $current" >&2
    failures=$((failures + 1))
  fi
done

[ "$failures" = 0 ] || { echo "$failures scenario(s) failed." >&2; exit 1; }
echo "All scenarios passed."
