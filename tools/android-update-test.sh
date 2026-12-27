#!/usr/bin/env bash
# Installs a beta over the previous one the way a player does, on an emulator without a window: the
# app finds the new version, downloads it, Android asks, and the files of the app are still there.
#   tools/android-update-test.sh <old APK> <new APK> <emulator (AVD)>
# The APKs come from tools/android-build.sh with two CARTOUCHE_VERSION, signed with the same key:
# those of target/apk, which run on an x86_64 emulator, not those of target/apk/phone.
# The emulator needs an image where `adb root` works ("google_apis", not "google_play"); it is
# started read-only, so nothing stays on it. Never a phone: the script only speaks to the emulator it
# started, through an adb server of its own. Needs ANDROID_HOME and python3.
set -euo pipefail
old=$(realpath "$1") new=$(realpath "$2") avd=$3
: "${ANDROID_HOME:?the Android SDK}"
app=org.cartouche.app
port=5584 web=8791
export ANDROID_ADB_SERVER_PORT=5038
out=${OUT:-$(mktemp -d)}
mkdir -p "$out/www"

adb() { "$ANDROID_HOME/platform-tools/adb" -s "emulator-$port" "$@"; }
stop() {
  adb emu kill >/dev/null 2>&1 || true
  kill "$server" 2>/dev/null || true
  "$ANDROID_HOME/platform-tools/adb" kill-server || true
}
die() {
  adb exec-out screencap -p >"$out/failure.png" || true
  adb logcat -d >"$out/logcat.txt" || true
  echo "FAILED: $* (see $out)" >&2
  exit 1
}
until_true() { # <what> <command>...
  local what=$1
  shift
  for _ in $(seq 60); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 2
  done
  die "$what"
}
badge() { # <apk> <name>
  "$ANDROID_HOME"/build-tools/36.0.0/aapt2 dump badging "$1" | sed -n "s/^package:.* $2='\([^']*\)'.*/\1/p"
}
code() { adb shell dumpsys package "$app" | sed -n 's/.*versionCode=\([0-9]*\).*/\1/p' | head -n 1; }
booted() { [ "$(adb shell getprop sys.boot_completed)" = 1 ]; }
rooted() { [ "$(adb shell id -u)" = 0 ]; }
updated() { [ "$(code)" = "$(badge "$new" versionCode)" ]; }
# Taps the middle of what shows this text, read from the screen as a screen reader would.
tap() { # <text, a regular expression>
  local bounds
  adb exec-out uiautomator dump /dev/tty >"$out/screen.xml" 2>/dev/null || return 1
  bounds=$(tr '>' '\n' <"$out/screen.xml" | grep -iE "(text|content-desc)=\"($1)\"" | head -n 1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p')
  [ -n "$bounds" ] || return 1
  read -r x1 y1 x2 y2 <<<"$bounds"
  adb shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
}

version=$(badge "$new" versionName)
cp "$new" "$out/www/new.apk"
cat >"$out/www/releases.json" <<EOF
[{"tag_name": "cores-1", "draft": false, "assets": []},
 {"tag_name": "v$version", "draft": false, "assets": [{"name": "cartouche-$version.apk",
  "size": $(stat -c %s "$new"), "digest": "sha256:$(sha256sum "$new" | cut -d' ' -f1)",
  "browser_download_url": "http://127.0.0.1:$web/new.apk"}]}]
EOF
python3 -m http.server --bind 127.0.0.1 --directory "$out/www" "$web" >"$out/web.log" 2>&1 &
server=$!
trap stop EXIT
nice -n 19 "$ANDROID_HOME/emulator/emulator" -avd "$avd" -port "$port" -read-only -no-snapshot -no-window \
  -no-audio -no-boot-anim -gpu swiftshader_indirect >"$out/emulator.log" 2>&1 &
adb wait-for-device
until_true "the emulator does not start" booted
# The connection may drop once or twice just after the start.
until_true "the emulator does not give root" adb root
until_true "the emulator is lost after root" rooted
adb reverse "tcp:$web" "tcp:$web" >/dev/null
adb shell setprop debug.cartouche.releases "http://127.0.0.1:$web/releases.json"

adb install "$old" >/dev/null
[ "$(code)" = "$(badge "$old" versionCode)" ] || die "the old version is not installed"
# A save, as the app would own it.
files=/data/data/$app/files
owner=$(adb shell stat -c %U "/data/data/$app")
adb shell "mkdir -p $files/saves && echo 'a position, made up' > $files/saves/made-up.save && chown -R $owner:$owner $files && restorecon -R $files"
adb shell am start -W -n "$app/.CartoucheActivity" >/dev/null
until_true "the app does not offer the update" tap Install
# The first time, Android has the player allow the app to install others, in its settings.
until_true "Android does not ask to allow the app" tap Settings
until_true "Android's settings do not open" tap "Allow from this source"
adb shell input keyevent KEYCODE_BACK
until_true "Android does not ask to confirm" tap "Update|Install"
until_true "the new version is not installed" updated
[ "$(adb shell cat $files/saves/made-up.save)" = 'a position, made up' ] || die "the save is gone"

adb shell am start -W -n "$app/.CartoucheActivity" >/dev/null
sleep 5
adb shell pidof "$app" >/dev/null || die "the new version does not stay open"
if tap Install; then die "the new version offers itself"; fi
adb exec-out screencap -p >"$out/updated.png"
echo "$(badge "$old" versionName) updated itself to $version and kept its files ($out)"
