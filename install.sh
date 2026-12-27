#!/bin/sh
# Installs Cartouche on Linux from a release, for the user, without root; run again, it updates.
#   curl -fsSL https://raw.githubusercontent.com/KristenJestin/cartouche/dev/install.sh | sh
#   … | sh -s -- --channel beta
#   … | sh -s -- --version 0.3.0-beta.12
#   … | sh -s -- --uninstall
# Without an option: the newest stable release, or the newest beta while there is none.
# PREFIX names another place than ~/.local. The games and saves are never touched.
# CARTOUCHE_RELEASES and CARTOUCHE_SOURCE name other places of the releases' API and of this
# repository's files (for tests).
# Everything is in functions, called on the last line: a download cut short runs nothing.
set -eu

repository=KristenJestin/cartouche
page=https://github.com/$repository/releases
id=org.cartouche.app

say() { echo "install.sh: $*"; }
fail() {
  echo "install.sh: $*" >&2
  exit 1
}
usage() {
  echo "install.sh: $*" >&2
  exit 2
}

# The API's answer at $1 in the file $2: 0 when it is there, 1 when it is not (404).
read_api() {
  code=$(curl -sSL -o "$2" -w '%{http_code}' -- "$1") || fail "cannot read $1 (is the network up?)"
  case "$code" in
    200) return 0 ;;
    404) return 1 ;;
    *) fail "cannot read $1: GitHub answered $code" ;;
  esac
}

# The Linux archives in an answer of the API, one line each: `X Y Z N version sha256 address`,
# where N is the number of the beta, and above them all for a stable release. Only a version's own
# tag gives an address of this shape: the emulators' release `cores-1` never does. A `name` and a
# `digest` come before the address in each asset of GitHub's answer.
archives() {
  tr ',' '\n' <"$1" | sed -n \
    -e 's/.*"name": *".*/N/p' \
    -e 's/.*"digest": *"sha256:\([0-9a-f]*\)".*/D \1/p' \
    -e 's|.*"browser_download_url": *"\([^"]*/download/v\([0-9][0-9a-z.-]*\)/cartouche-\([0-9][0-9a-z.-]*\)-linux-x86_64\.tar\.gz\)".*|U \2 \3 \1|p' |
    awk '
      $1 == "N" { sum = "-" }
      $1 == "D" { sum = $2 }
      $1 == "U" && $2 == $3 && $2 ~ /^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$/ {
        split($2, part, /[.-]/)
        print part[1], part[2], part[3], (part[4] == "beta" ? part[5] : 999999999), $2, (sum == "" ? "-" : sum), $4
      }'
}

# The highest version of the lines on the input.
highest() { sort -k 1,1n -k 2,2n -k 3,3n -k 4,4n | tail -n 1; }

# Sets `version`, `sum` and `url` from the releases: $1 is the channel asked for, $2 the version.
choose() {
  list=$work/list
  : >"$list"
  if [ -n "$2" ]; then
    if read_api "$api/releases/tags/v$2" "$work/answer"; then
      archives "$work/answer" | awk -v want="$2" '$5 == want' >"$list"
    fi
    [ -s "$list" ] || fail "there is no release $2 for Linux x86_64 (see $page)"
  else
    read_api "$api/releases?per_page=100" "$work/answer" || fail "cannot read the releases at $api"
    archives "$work/answer" >"$list"
    # The betas can fill the page of the list: the last stable release is asked for apart.
    if read_api "$api/releases/latest" "$work/latest"; then archives "$work/latest" >>"$list"; fi
  fi
  case "$1" in
    # A stable release is above its own betas, and the beta channel takes it too.
    beta) chosen=$(highest <"$list") ;;
    *)
      chosen=$(awk '$4 == 999999999' "$list" | highest)
      if [ -z "$chosen" ] && [ -z "$1" ]; then chosen=$(highest <"$list"); fi
      [ -n "$chosen" ] || [ "$1" != stable ] || fail "there is no stable release yet: try --channel beta"
      ;;
  esac
  [ -n "$chosen" ] || fail "there is no release for Linux x86_64 (see $page)"
  read -r _ _ _ _ version sum url <<CHOSEN
$chosen
CHOSEN
}

# Caches that some desktops read: never required. An icon cache is only refreshed where there is
# one, as a new one would go stale with the next program installed by hand.
refresh() {
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$applications" >/dev/null 2>&1 || true
  fi
  if [ -d "$icons" ]; then
    touch "$icons" 2>/dev/null || true
    if [ -f "$icons/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
      gtk-update-icon-cache -f -t "$icons" >/dev/null 2>&1 || true
    fi
  fi
}

# Whether $link is the link this script makes.
our_link() {
  [ -L "$link" ] && case "$(readlink "$link")" in
    ../lib/cartouche/cartouche | "$lib/cartouche") true ;;
    *) false ;;
  esac
}

# The icons of other sizes an install by hand may have left: they would hide the new one.
remove_sized_icons() {
  for size in 48x48 128x128 256x256; do
    rm -f "${icons:?}/${size:?}/apps/${id:?}.png"
  done
}

uninstall() {
  if our_link; then rm -f "${link:?}"; fi
  # A folder that is not Cartouche's program is somebody else's.
  if [ -f "$lib/cartouche" ]; then rm -rf "${lib:?}"; fi
  rm -f "${applications:?}/${id:?}.desktop" "${icons:?}/scalable/apps/${id:?}.svg"
  remove_sized_icons
  refresh
  say "Cartouche is removed from $prefix. Your games and saves are where they were."
}

# Puts back what was there when the swap did not finish, and removes what was being made.
clean_up() {
  if [ -n "$old" ] && [ -e "$old" ]; then
    if [ -e "$lib" ]; then rm -rf "${old:?}"; else mv "$old" "$lib"; fi
  fi
  rm -rf "${work:?}"
  if [ -n "$new" ]; then rm -rf "${new:?}"; fi
  if [ -n "$entry" ]; then rm -f "${entry:?}"; fi
  if [ -n "$icon" ]; then rm -f "${icon:?}"; fi
}

# Puts in $2 the file $1 of the desktop: the archive's, or for a release made before the archives
# carried it, the repository's.
desktop_file() {
  if [ -f "$new/share/$1" ]; then
    cp "$new/share/$1" "$2"
  else
    curl -fsSL -o "$2" -- "$source/assets/linux/${1##*/}" ||
      fail "cannot download ${1##*/}: nothing was installed"
  fi
}

install_release() {
  for program in curl tar sha256sum sort sed awk; do
    command -v "$program" >/dev/null 2>&1 || fail "$program is needed"
  done
  if [ -e "$link" ] && [ ! -L "$link" ]; then
    fail "$link is a file this script did not make: move it away"
  fi
  [ ! -e "$lib" ] || [ -f "$lib/cartouche" ] ||
    fail "$lib holds something else than Cartouche: move it away"

  work=$(mktemp -d)
  new='' old='' entry='' icon=''
  trap clean_up EXIT
  trap 'exit 130' INT TERM HUP

  choose "$1" "$2"
  [ "$sum" != - ] || fail "GitHub gives no SHA-256 for Cartouche $version: nothing was installed"
  say "downloading Cartouche $version"
  curl -fsSL -o "$work/archive.tar.gz" -- "$url" || fail "cannot download $url: nothing was installed"
  echo "$sum  $work/archive.tar.gz" | sha256sum -c >/dev/null 2>&1 ||
    fail "the SHA-256 of the archive is not the one GitHub gives: nothing was installed"

  # Unpacked beside its place, so that taking it is a rename.
  mkdir -p "${lib%/*}" "$bin" "$applications" "$icons/scalable/apps"
  new=$(mktemp -d "${lib%/*}/.cartouche.new.XXXXXX")
  chmod 755 "$new"
  tar -xzf "$work/archive.tar.gz" -C "$new" --strip-components=1 ||
    fail "the archive cannot be unpacked: nothing was installed"
  [ -x "$new/cartouche" ] || fail "the archive holds no program: nothing was installed"
  for core in mgba melondsds; do
    [ -s "$new/cores/lib${core}_libretro.so" ] ||
      fail "the archive lacks the emulator $core: nothing was installed"
  done

  entry=$applications/.$id.desktop.new
  icon=$icons/scalable/apps/.$id.svg.new
  desktop_file "applications/$id.desktop" "$work/entry"
  desktop_file "icons/hicolor/scalable/apps/$id.svg" "$icon"
  # A path with a space, or the like, is quoted in an entry.
  case "$link" in
    *[!A-Za-z0-9/._+-]*) command="\"$link\"" ;;
    *) command=$link ;;
  esac
  COMMAND=$command awk '/^#/ { next } /^Exec=/ { print "Exec=" ENVIRON["COMMAND"]; next } { print }' \
    "$work/entry" >"$entry"
  chmod 644 "$entry" "$icon"
  rm -rf "${new:?}/share"

  # The whole folder at once: never the new program with the old emulators. A running Cartouche
  # keeps what it has open.
  old=${lib%/*}/.cartouche.old.$$
  if [ -e "$lib" ]; then mv "$lib" "$old"; fi
  mv -T "$new" "$lib" || fail "cannot put Cartouche in $lib: the version before stays"
  ln -sfn ../lib/cartouche/cartouche "$link"
  mv -f "$entry" "$applications/$id.desktop"
  mv -f "$icon" "$icons/scalable/apps/$id.svg"
  remove_sized_icons
  # What a run that was killed may have left.
  rm -rf "${lib%/*}"/.cartouche.new.?????? "${lib%/*}"/.cartouche.old.[0-9]*
  refresh

  say "Cartouche $version is installed in $prefix."
  case ":${PATH:-}:" in
    *":$bin:"*) ;;
    *) say "note: $bin is not in your PATH." ;;
  esac
}

main() {
  channel='' wanted='' remove=''
  while [ $# -gt 0 ]; do
    case "$1" in
      --channel | --version)
        if [ $# -lt 2 ] || [ -z "$2" ]; then usage "$1 needs a value"; fi
        if [ "$1" = --channel ]; then channel=$2; else wanted=$2; fi
        shift 2
        ;;
      --uninstall)
        remove=1
        shift
        ;;
      *) usage "unknown argument $1" ;;
    esac
  done
  case "$channel" in '' | stable | beta) ;; *) usage "the channel is stable or beta" ;; esac
  [ -z "$channel" ] || [ -z "$wanted" ] || usage "--version names a release: it goes without --channel"
  # Written into an address: a version, nothing else.
  case "$wanted" in
    *[!0-9a-z.-]*) usage "$wanted is not a version (X.Y.Z or X.Y.Z-beta.N)" ;;
    '' | [0-9]*.[0-9]*.[0-9]*) ;;
    *) usage "$wanted is not a version (X.Y.Z or X.Y.Z-beta.N)" ;;
  esac

  [ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] ||
    fail "this script installs on Linux x86_64 only: see $page"
  [ "$(id -u)" != 0 ] || fail "do not run it as root: it installs for your user"

  api=${CARTOUCHE_RELEASES:-https://api.github.com/repos/$repository}
  source=${CARTOUCHE_SOURCE:-https://raw.githubusercontent.com/$repository/dev}
  prefix=${PREFIX:-${HOME:?HOME is not set: say where to install with PREFIX}/.local}
  # The characters an entry of the applications menu cannot hold as they are.
  case "$prefix" in
    *[\"\`\$\\%]*) fail "PREFIX cannot hold \" \` \$ \\ or %" ;;
    /*) ;;
    *) prefix=$PWD/$prefix ;;
  esac
  bin=$prefix/bin
  link=$bin/cartouche
  lib=$prefix/lib/cartouche
  applications=$prefix/share/applications
  icons=$prefix/share/icons/hicolor

  if [ -n "$remove" ]; then uninstall; else install_release "$channel" "$wanted"; fi
}

main "$@"
