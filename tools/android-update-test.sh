#!/usr/bin/env bash
# Installs a beta over the previous one the way a player does, on an emulator without a window: the
# app finds the new version and downloads it. An installation cut short is cleared at the next launch;
# one refused or left is offered again. Then the new version installs, without Android's window from
# Android 12 on, with it once before; a notification opens it, and the files of the app are still there.
#   tools/android-update-test.sh <old APK> <new APK> <emulator (AVD)>
# NOTIFICATIONS=no refuses them (Android 13 and later): all the rest must be the same.
# REOPEN=yes ends otherwise: the app is killed once Android installs the new version, and opened again
# at once. It must say that the installation goes on, which the last line tells.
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
  if [ -n "$emulator" ]; then
    # Until it has ended it keeps its port, and the next one would start without.
    timeout 10 "$ANDROID_HOME/platform-tools/adb" -s "emulator-$port" emu kill >/dev/null 2>&1 || kill "$emulator" || true
    for _ in $(seq 30); do kill -0 "$emulator" 2>/dev/null && sleep 1 || break; done
    kill -9 "$emulator" 2>/dev/null || true
  fi
  kill "$server" 2>/dev/null || true
  "$ANDROID_HOME/platform-tools/adb" kill-server || true
}
die() {
  if seen 2>/dev/null; then
    adb exec-out screencap -p >"$out/failure.png" || true
    adb logcat -d >"$out/logcat.txt" || true
  fi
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
seen() { [ "$(adb get-state)" = device ]; }
booted() { [ "$(adb shell getprop sys.boot_completed)" = 1 ]; }
rooted() { [ "$(adb shell id -u)" = 0 ]; }
updated() { [ "$(code)" = "$(badge "$new" versionCode)" ]; }
# The place of what shows this text, read from the screen as a screen reader would.
place() { # <text, a regular expression>
  adb exec-out uiautomator dump /dev/tty >"$out/screen.xml" 2>/dev/null || return 1
  tr '>' '\n' <"$out/screen.xml" | grep -iE "(text|content-desc)=\"($1)\"" | head -n 1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p'
}
shows() { [ -n "$(place "$1")" ]; }
# Taps its middle.
tap() { # <text, a regular expression>
  local bounds
  bounds=$(place "$1")
  [ -n "$bounds" ] || return 1
  read -r x1 y1 x2 y2 <<<"$bounds"
  adb shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
}

start() { adb shell am start -W -n "$app/.CartoucheActivity" >/dev/null; }
# Android 11 stops the app each time it is allowed, or not, to install others: the player opens it.
come_back() { if [ "$sdk" = 30 ]; then sleep 2 && start; fi; }
# The installations of the app that Android holds, whatever became of them.
sessions() {
  adb shell dumpsys package installs | sed -n '/^ *Active install sessions/,/^ *Historical/p' | grep -c "Session [0-9]*:" || true
}
no_session() { [ "$(sessions)" = 0 ]; }
one_session() { [ "$(sessions)" = 1 ]; }
# The windows of Android's that the app opened so far. Android 9 has other names for both.
windows() {
  adb logcat -d -s ActivityTaskManager ActivityManager |
    grep -cE "START.*CONFIRM_(INSTALL|PERMISSIONS).*from uid $uid" || true
}
notified() { adb shell dumpsys notification --noredact | grep -q "NotificationRecord.*pkg=$app"; }
in_front() { adb shell dumpsys activity activities | grep -E "ResumedActivity" | grep -q "$app"; }
offered() { shows Install; }
ended() { updated || offered; }
# Waits on the emulator itself for the installation to begin: it lasts a second or two.
reopen() {
  adb shell "for each in \$(seq 2000); do
    if dumpsys package installs | sed -n '/^ *Active install sessions/,/^ *Historical/p' |
      grep -qE 'mProgress=(0[.](8[5-9]|9)|1)'; then
      am force-stop $app; am start -n $app/.CartoucheActivity; echo reopened; exit
    fi
  done" >"$out/reopen.log" 2>&1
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
emulator=
trap stop EXIT
# Before the emulator, which says once that it is there.
"$ANDROID_HOME/platform-tools/adb" start-server
nice -n 19 "$ANDROID_HOME/emulator/emulator" -avd "$avd" -port "$port" -read-only -no-snapshot -no-window \
  -no-audio -no-boot-anim -gpu swiftshader_indirect >"$out/emulator.log" 2>&1 &
emulator=$!
until_true "adb does not see the emulator" seen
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
uid=$(adb shell dumpsys package "$app" | sed -n 's/.*\(userId\|appId\)=\([0-9]*\).*/\2/p' | head -n 1)
sdk=$(adb shell getprop ro.build.version.sdk)
start
until_true "the app does not offer the update" tap Install
if [ "$sdk" -ge 33 ]; then
  if [ "${NOTIFICATIONS:-yes}" = yes ]; then answer=Allow; else answer="Don.t allow"; fi
  until_true "Android does not ask about the notifications" tap "$answer"
fi

# Cut short: the app is stopped while Android waits for the player.
until_true "Android does not hold the installation" one_session
until_true "Android does not ask to allow the app" tap "Cancel"
come_back
until_true "a refusal leaves the installation there" no_session
until_true "the app does not offer the update again" tap Install
until_true "Android does not hold the installation" one_session
adb shell am force-stop "$app"
one_session || die "the installation was not cut short"
start
until_true "the installation cut short is not cleared" no_session

# The first time, Android has the player allow the app to install others, in its settings, then
# confirm, on every version. The notifications are not asked for again.
until_true "the app does not offer the update after it was cut short" tap Install
until_true "Android does not ask to allow the app" tap Settings
until_true "Android's settings do not open" tap "Allow from this source"
adb shell input keyevent KEYCODE_BACK
until_true "Android does not ask to confirm" shows "Update|Install"
# Left without an answer: the app says no more that it installs, and offers it again.
adb shell input keyevent KEYCODE_HOME
start
until_true "the installation the player left is not cleared" no_session
until_true "the update the player left is not offered again" offered
[ "$(code)" = "$(badge "$old" versionCode)" ] || die "the update the player left is installed"

# From here on Android knows the app: the ordinary update.
before=$(windows)
if [ "${REOPEN:-no}" = yes ]; then
  # What was said before is not about this installation.
  adb logcat -c
  reopen &
  reopening=$!
fi
until_true "the app does not install again" tap Install
if [ "$sdk" -lt 31 ]; then
  until_true "Android does not ask to confirm" tap Cancel
  until_true "the refusal leaves the installation there" no_session
  [ "$(code)" = "$(badge "$old" versionCode)" ] || die "the update refused is installed"
  before=$(windows)
  until_true "the update refused is not offered again" tap Install
  until_true "Android does not ask to confirm" tap "Update|Install"
fi
if [ "${REOPEN:-no}" = yes ]; then
  wait "$reopening" || true
  grep -q reopened "$out/reopen.log" || die "Android was never seen installing"
  until_true "the installation neither ends nor is offered again" ended
  [ "$(adb shell cat $files/saves/made-up.save)" = 'a position, made up' ] || die "the save is gone"
  start
  until_true "the app does not open after the installation" in_front
  adb logcat -d >"$out/logcat.txt"
  if grep -q "an installation of an earlier launch goes on" "$out/logcat.txt"; then
    echo "Android API $sdk: the app opened again knew of the installation ($out)"
  else
    echo "Android API $sdk: NOT SEEN, the installation ended before the app was open: try again ($out)"
  fi
  exit
fi
until_true "the new version is not installed" updated
if [ "$sdk" -lt 31 ]; then expected=1; else expected=0; fi
shown=$(($(windows) - before))
[ "$shown" = "$expected" ] || die "Android showed $shown windows, not $expected"
[ "$(adb shell cat $files/saves/made-up.save)" = 'a position, made up' ] || die "the save is gone"

if [ "$sdk" -ge 33 ] && [ "${NOTIFICATIONS:-yes}" != yes ]; then
  sleep 5
  if notified; then die "a notification that was refused shows"; fi
  start
else
  until_true "no notification says that the app is up to date" notified
  if in_front; then die "the app came back by itself"; fi
  adb shell cmd statusbar expand-notifications
  sleep 2
  adb exec-out screencap -p >"$out/notification.png"
  until_true "the notification does not show" tap "Cartouche is up to date"
fi
until_true "the new version does not open" in_front
if notified; then die "the notification stays"; fi
sleep 5
adb shell pidof "$app" >/dev/null || die "the new version does not stay open"
if offered; then die "the new version offers itself"; fi
adb exec-out screencap -p >"$out/updated.png"
adb logcat -d >"$out/logcat.txt"
echo "Android API $sdk: $(badge "$old" versionName) updated itself to $version, with $expected window, and kept its files ($out)"
