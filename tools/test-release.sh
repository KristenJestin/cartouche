#!/usr/bin/env bash
# Tests what a beta and a release are made with (docs/releases.md), on throwaway git repositories and
# with throwaway keys: the version (tools/version.sh), Android's code for it
# (tools/version-code.sh), the notes (tools/changelog.sh, with a `gh` standing for GitHub's API),
# the scripts of the workflows and the step that signs. Nothing here reaches GitHub.
#   tools/test-release.sh            every scenario
#   tools/test-release.sh <name>...  those scenarios only
# The signature is tried where ANDROID_HOME is an Android SDK, as on GitHub's runners.
# Taken from Bobine's.
# shellcheck disable=SC2329
set -uo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# None of the machine's git settings, and a fixed author.
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.invalid

failures=0
current=
fail() {
  echo "FAIL: $current: $*" >&2
  failures=$((failures + 1))
}
# expect <what> <wanted> <got>
expect() { [ "$2" = "$3" ] || fail "$1: wanted '$2', got '$3'"; }
# expect_in <what> <needle> <haystack>
expect_in() { [[ $3 == *"$2"* ]] || fail "$1: '$2' is not in: $3"; }
# expect_not_in <what> <needle> <haystack>
expect_not_in() { [[ $3 != *"$2"* ]] || fail "$1: '$2' should not be in: $3"; }

# A fresh repository on `main`, made the current folder, with a `gh` that answers from files.
repo() {
  dir=$(mktemp -d "$work/repo.XXXXXX")
  cd "$dir" || exit 1
  git init --quiet --initial-branch=main
  mkdir -p .fake/bin .fake/prs
  # `gh api repos/{owner}/{repo}/pulls/<n> --jq <expression>`: the author's association on a
  # line, then the description; a failure for a pull request marked unreadable.
  cat >.fake/bin/gh <<'EOF'
#!/bin/sh
[ "$1" = api ] && [ "$3" = --jq ] || exit 2
prs=$(dirname "$0")/../prs n=${2##*/}
[ ! -e "$prs/$n.unreadable" ] || exit 1
cat "$prs/$n.association" 2>/dev/null || echo OWNER
cat "$prs/$n" 2>/dev/null || true
EOF
  chmod 755 .fake/bin/gh
  printf '.fake/\n' >.git/info/exclude
}
# commit <subject> [<body>]
commit() {
  if [ $# -gt 1 ]; then
    git commit --quiet --allow-empty -m "$1" -m "$2"
  else
    git commit --quiet --allow-empty -m "$1"
  fi
}
# pr <number> <description> [<association>]
pr() {
  printf '%s\n' "$2" >".fake/prs/$1"
  if [ $# -gt 2 ]; then printf '%s\n' "$3" >".fake/prs/$1.association"; fi
}
version() { "$root/tools/version.sh" "$@"; }
changelog() { PATH="$PWD/.fake/bin:$PATH" "$root/tools/changelog.sh" "$@"; }
code() { "$root/tools/version-code.sh" "$@"; }

# --- the version --------------------------------------------------------------------------------

version_counts_feat_and_fix_since_the_last_tag() {
  repo
  commit "chore(repo): lay the base"
  commit "feat(gui): an old feature"
  git tag v0.2.0
  commit "docs(repo): a word"
  expect "nothing that bumps is the next patch" 0.2.1-beta.1 "$(version beta)"
  commit "fix(emu): a fix"
  expect "a fix moves the patch" 0.2.1-beta.2 "$(version beta)"
  # A pre-release tag is not a release to count from.
  git tag v0.2.1-beta.2
  commit "feat(library): a feature"
  expect "a feature moves the minor in 0.x" 0.3.0-beta.3 "$(version beta)"
  commit "fix(romm): another fix"
  expect "the stable is the beta without its pre-release" 0.3.0 "$(version stable)"
  expect "the beta counts every commit since the tag" 0.3.0-beta.4 "$(version beta)"
  commit "refactor(library)!: a breaking change"
  expect "a breaking change moves the minor before 1.0" 0.3.0-beta.5 "$(version beta)"
}

a_breaking_change_moves_the_major_from_1_0() {
  repo
  commit "chore(repo): lay the base"
  git tag v1.4.2
  commit "fix(emu): a fix"
  expect "a fix moves the patch" 1.4.3 "$(version stable)"
  commit "feat(gui): a feature"
  expect "a feature moves the minor" 1.5.0 "$(version stable)"
  commit "fix(gui): it changes the files" "BREAKING CHANGE: the settings file is read differently"
  expect "a BREAKING CHANGE footer moves the major" 2.0.0 "$(version stable)"
}

without_a_release_the_versions_count_from_0_0_0() {
  repo
  commit "chore(repo): lay the base"
  commit "fix(gui): a fix"
  expect "from 0.0.0 and the first commit" 0.0.1-beta.2 "$(version beta)"
}

a_rerun_on_main_after_the_release_publishes_nothing() {
  repo
  commit "feat(gui): a feature"
  git tag v0.3.0
  local status=0
  out=$(version stable 2>&1) || status=$?
  expect "nothing since the release exits 3" 3 "$status"
  expect_in "it says why" "nothing to release since v0.3.0" "$out"
}

release_as_raises_the_minor() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "fix(emu): a fix" "Release-As: 0.5.0"
  expect "Release-As sets the next version" 0.5.0-beta.1 "$(version beta)"
  commit "feat(gui): a feature"
  expect "the betas after it keep it" 0.5.0-beta.2 "$(version beta)"
  commit "fix(gui): one more" "Release-As: 0.6.0"
  expect "a later one replaces it" 0.6.0 "$(version stable)"
  git tag v0.6.0
  commit "fix(gui): after the release"
  expect "it is forgotten once released" 0.6.1-beta.1 "$(version beta)"
}

release_as_below_the_computed_version_fails() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "feat(gui): a feature" "Release-As: 0.2.5"
  local sha status=0
  sha=$(git rev-parse HEAD)
  out=$(version beta 2>&1) || status=$?
  expect "a value below the computed one exits 1" 1 "$status"
  expect_in "it names the commit" "$sha" "$out"
  expect_in "it says the computed version" "below the computed 0.3.0" "$out"
  repo
  commit "fix(gui): a fix" "Release-As: 1.0"
  status=0
  out=$(version beta 2>&1) || status=$?
  expect "a value that is not X.Y.Z exits 1" 1 "$status"
  expect_in "it says what is wrong" "which is not X.Y.Z" "$out"
}

a_later_release_as_replaces_a_wrong_one() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "feat(gui): a feature" "Release-As: 1.0"
  local status=0
  version beta >/dev/null 2>&1 || status=$?
  expect "the wrong one fails the build" 1 "$status"
  commit "chore(repo): correct the version" "Release-As: 0.4.0"
  expect "not X.Y.Z, replaced" 0.4.0-beta.2 "$(version beta)"
  commit "fix(gui): a fix" "Release-As: 0.1.0"
  status=0
  version beta >/dev/null 2>&1 || status=$?
  expect "below the computed one fails the build" 1 "$status"
  commit "chore(repo): correct the version again" "Release-As: 0.3.0"
  expect "below, replaced" 0.3.0-beta.4 "$(version beta)"
  commit "fix(gui): a typo" "Release-As: 3.0.0"
  expect "too high is taken" 3.0.0-beta.5 "$(version beta)"
  commit "chore(repo): undo the typo" "Release-As: 0.3.0"
  expect "too high, replaced" 0.3.0-beta.6 "$(version beta)"
}

a_release_as_below_an_existing_prerelease_is_refused() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "feat(gui): a feature" "Release-As: 0.4.0"
  expect "the first beta" 0.4.0-beta.1 "$(version beta)"
  git tag v0.4.0-beta.1
  commit "fix(gui): a fix"
  git tag v0.4.0-beta.2
  commit "fix(gui): another fix"
  expect "the third beta" 0.4.0-beta.3 "$(version beta)"
  git tag v0.4.0-beta.3
  commit "chore(repo): lower the version" "Release-As: 0.3.0"
  expect "the lowering itself is accepted: no tag is named twice" 0.3.0-beta.4 "$(version beta)"
  git tag v0.3.0-beta.4
  expect "a run again of the same commit is not a collision" 0.3.0-beta.4 "$(version beta)"
  git tag v0.3.0
  commit "feat(gui): after the release"
  local status=0 out
  out=$(version beta 2>&1) || status=$?
  expect "the beta that would reuse a published tag exits 1" 1 "$status"
  expect_in "it names the tag" "v0.4.0-beta.1" "$out"
  expect_in "it gives the way out" "Release-As" "$out"
  expect "it prints no version" "" "$(version beta 2>/dev/null)"
  commit "chore(repo): move above it" "Release-As: 0.4.1"
  expect "a later Release-As above it moves on" 0.4.1-beta.2 "$(version beta)"
}

two_builds_in_a_row_have_rising_codes() {
  repo
  local previous=0 now subject
  for subject in "chore(repo): lay the base" "fix(gui): a fix" "docs(repo): a word" \
    "feat(gui): a feature" "fix(gui): another"; do
    commit "$subject"
    now=$(code "$(version beta)")
    [ "$now" -gt "$previous" ] || fail "\"$subject\" has the code $now, not above $previous"
    previous=$now
  done
}

a_release_is_above_its_betas_and_under_the_next() {
  repo
  commit "feat(gui): a feature"
  local beta release next
  beta=$(code "$(version beta)") release=$(code "$(version stable)")
  [ "$release" -gt "$beta" ] || fail "the release ($release) is not above its beta ($beta)"
  git tag "v$(version stable)"
  commit "docs(repo): a word"
  next=$(code "$(version beta)")
  [ "$next" -gt "$release" ] || fail "the next beta ($next) is not above the release ($release)"
  expect "a beta" 4013012 "$(code 0.4.1-beta.12)"
  expect "a release" 4019999 "$(code 0.4.1)"
  local refused
  for refused in 0.100.0 21.0.0 0.4 0.4.1-local 0.4.1-beta 0.4.1-beta.0 0.4.1-beta.6999; do
    if code "$refused" >/dev/null 2>&1; then fail "$refused was given a code"; fi
  done
}

the_emulators_release_is_not_a_version() {
  repo
  commit "feat(gui): a feature"
  git tag cores-1
  git tag v0.1.0-beta.1
  commit "fix(gui): a fix"
  git tag cores-2
  expect "the version counts through it" 0.1.0-beta.2 "$(version beta)"
  expect "it is not the last release" "" "$(version base)"
  if code cores-1 >/dev/null 2>&1; then fail "it was given a code"; fi
  if release_check dev cores-1; then fail "it could be published as a version"; fi
  # Older than thirty betas, and still never named.
  expect_not_in "the betas to delete" cores "$({ echo cores-1; betas 0.1.0 40; echo cores-2; } | old_betas)"
}

# --- the notes ----------------------------------------------------------------------------------

changelog_groups_notes_by_area() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "fix(emu): the sound comes back after a pause (#10)"
  pr 10 $'Something.\n\nNote: The sound comes back after a pause.\n\nCloses #9'
  commit "feat(gui): a dark theme (#11)"
  pr 11 $'Note: Choose a dark theme in Settings.'
  commit "feat(emu): play faster (#12)"
  pr 12 $'Note: Play faster.\r\n'
  commit "feat(romm): search everything (#13)"
  pr 13 'Note: Find a game by its name.'
  commit "feat(android): the phone (#14)"
  pr 14 'Note: Play on a phone.'
  commit "feat(repo): something else (#15)"
  pr 15 'Note: Something else.'
  commit "ci(ci): faster (#16)"
  commit "feat(gui): without a note (#17)"
  pr 17 'No note here.'
  local out
  out=$(changelog --at HEAD) || fail "changelog.sh failed"
  local wanted
  wanted=$(
    cat <<'EOF'
### Playing

- Play faster. (#12)

### Library

- Find a game by its name. (#13)

### Interface

- Choose a dark theme in Settings. (#11)

### Android

- Play on a phone. (#14)

### Other

- Something else. (#15)

### Fixed

- The sound comes back after a pause. (#10)

### All changes

#### Features

- **gui**: a dark theme (#11)
- **emu**: play faster (#12)
- **romm**: search everything (#13)
- **android**: the phone (#14)
- **repo**: something else (#15)
- **gui**: without a note (#17)

#### Fixes

- **emu**: the sound comes back after a pause (#10)

#### Other changes

- **ci**: faster (#16)
EOF
  )
  expect "the notes by area, the fixes last, then every subject" "$wanted" "$out"
}

changelog_fails_when_a_note_cannot_be_read() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "feat(gui): a feature (#21)"
  touch .fake/prs/21.unreadable
  local status=0 out
  out=$(changelog --at HEAD 2>&1) || status=$?
  [ "$status" != 0 ] || fail "it succeeded without the note of #21"
  expect_in "it names the pull request" "#21 could not be read" "$out"
}

a_note_from_an_outside_author_is_not_used() {
  repo
  commit "chore(repo): lay the base"
  git tag v0.2.0
  commit "feat(gui): a feature (#22)"
  pr 22 'Note: Something written by someone else.' CONTRIBUTOR
  local out
  out=$(changelog --at HEAD)
  expect_not_in "the note" "Something written" "$out"
  expect_in "the subject stays in the raw list" "- **gui**: a feature (#22)" "$out"
}

the_changelog_of_a_beta_counts_from_the_last_release() {
  repo
  commit "feat(gui): released already (#1)"
  pr 1 'Note: Released already.'
  git tag v0.2.0
  commit "fix(gui): new (#2)"
  pr 2 'Note: New.'
  local out
  out=$(changelog --at HEAD)
  expect_not_in "what the release held" "Released already" "$out"
  expect_in "what came after it" "- New. (#2)" "$out"
}

# --- the workflows ------------------------------------------------------------------------------

release_check() { # <branch> <version>
  "$root/.github/scripts/release-tag.sh" "$1" "$2" >/dev/null 2>&1
}

publish_takes_only_the_shape_its_branch_gives() {
  release_check dev 0.3.0-beta.12 || fail "a beta on dev is refused"
  release_check main 0.3.0 || fail "a release on main is refused"
  local wrong
  for wrong in "dev 0.3.0" "main 0.3.0-beta.12" "feat/3-x 0.3.0-beta.1" "dev 0.0.0-local" "dev 0.3.0-beta.0" \
    "dev " $'dev 0.3.0-beta.1\n::error::x'; do
    if release_check "${wrong%% *}" "${wrong#* }"; then fail "'$wrong' is accepted"; fi
  done
}

old_betas() { "$root/.github/scripts/old-betas.sh"; }
betas() { # <version> <how many>
  for n in $(seq "$2"); do echo "v$1-beta.$n"; done | sort
}

each_version_keeps_its_last_ten_betas() {
  local out
  out=$({ betas 0.1.0 12; echo v0.1.0; betas 0.2.0 10; echo v0.2.0-alpha.1; } | old_betas)
  expect "the oldest go, and only betas" $'v0.1.0-beta.1\nv0.1.0-beta.2' "$out"
  expect "nothing to delete" "" "$(printf '' | old_betas)"
  expect "thirty at most in one go" 30 "$(betas 0.1.0 100 | old_betas | wc -l)"
}

# job_of <job> [<workflow>]: the lines of a job, from its name to the next job's.
job_of() {
  awk -v job="  $1:" '$0 == job { on = 1; next } on && /^  [a-z]/ { exit } on' "$root/.github/workflows/${2:-ci.yml}"
}
# run_of <step>: the script of a step, from the lines of its job.
run_of() {
  awk -v name="- name: $1" '
    index($0, name) { on = 1 }
    on == 1 && /run: \|$/ { on = 2; next }
    on == 2 && /^ {0,9}[^ ]/ { exit }
    on == 2 { sub(/^          /, ""); print }'
}

the_signing_job_runs_nothing_of_ours_nor_of_a_stranger() {
  local job
  job=$(job_of android-sign | grep -v '^ *#')
  expect_in "its environment" "environment: android-sign" "$job"
  expect_not_in "no checkout" "actions/checkout" "$job"
  expect "only GitHub's own actions" "" "$(grep 'uses:' <<<"$job" | grep -vE 'uses: actions/(download|upload)-artifact@')"
  expect "the secrets are named in this job only" \
    "$(grep -c 'secrets\.' <<<"$job")" "$(cat "$root"/.github/workflows/*.yml | grep -c 'secrets\.')"
  expect_in "publish waits for it" "android-sign" "$(job_of publish | grep 'needs:')"
}

# The step that signs, run as the runner does, on an empty APK and with throwaway keys.
a_wrong_certificate_stops_the_publication() {
  local sdk=${ANDROID_HOME:-} tools platform
  if [ ! -d "$sdk/build-tools" ] || ! command -v keytool >/dev/null; then
    [ -z "${CI:-}" ] || fail "no Android SDK on this runner"
    echo "skipped, it needs ANDROID_HOME and keytool: $current"
    return
  fi
  tools=$sdk/build-tools/$(ls "$sdk/build-tools" | grep -E '^[0-9.]+$' | sort -V | tail -n 1)
  platform=$(ls -d "$sdk"/platforms/android-*/android.jar | sort -V | tail -n 1)
  dir=$(mktemp -d "$work/sign.XXXXXX")
  cd "$dir" || exit 1
  local who
  for who in ours theirs debug; do
    keytool -genkeypair -keystore "$who.keystore" -storepass throwaway -keypass throwaway -alias key \
      -keyalg RSA -keysize 2048 -dname CN=test >/dev/null 2>&1
  done
  local ours
  ours=$(keytool -exportcert -keystore ours.keystore -storepass throwaway -alias key 2>/dev/null | sha256sum | cut -d' ' -f1)
  cat >AndroidManifest.xml <<'EOF'
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.example.empty">
  <uses-sdk android:minSdkVersion="28" android:targetSdkVersion="35" />
</manifest>
EOF
  mkdir debug
  "$tools/aapt2" link -o raw.apk --manifest AndroidManifest.xml -I "$platform" || fail "no APK to sign"
  "$tools/zipalign" -P 16 4 raw.apk aligned.apk
  # As the android job leaves it: signed with a debug key.
  "$tools/apksigner" sign --ks debug.keystore --ks-pass pass:throwaway --out debug/app.apk aligned.apk
  job_of android-sign | run_of "Sign the APK" >step.sh
  sign() { # <keystore>
    rm -rf signed
    KEYSTORE_BASE64=$(base64 -w0 "$1") KEYSTORE_PASSWORD=throwaway KEY_ALIAS=key KEY_PASSWORD=throwaway \
      VERSION=0.1.0-beta.1 CERTIFICATE_SHA256=$ours bash -eo pipefail step.sh >sign.log 2>&1
  }
  sign ours.keystore || fail "our key is refused: $(cat sign.log)"
  [ -f signed/cartouche-0.1.0-beta.1.apk ] || fail "no signed APK"
  expect "the debug signature is gone" 1 \
    "$("$tools/apksigner" verify --print-certs signed/*.apk | grep -c 'certificate SHA-256')"
  if sign theirs.keystore; then fail "another key is accepted"; fi
  expect_in "it says why" "not signed with the key" "$(cat sign.log)"
  [ ! -e signed ] || fail "an APK signed with another key is left to publish"
  if KEYSTORE_BASE64='' KEYSTORE_PASSWORD=x KEY_ALIAS=x KEY_PASSWORD=x bash -eo pipefail step.sh >sign.log 2>&1; then
    fail "a beta is published without the key"
  fi
}

# --- a beta overtaken, a release of an older commit ---------------------------------------------

# The step `Publish`, run as the runner does, with a `gh` whose `release create` fails as told.
# publish <branch> <head of dev> [<what gh says>]; sets `status` and `out`.
publish() {
  dir=$(mktemp -d "$work/publish.XXXXXX")
  cd "$dir" || exit 1
  mkdir bin files
  cat >bin/gh <<'EOF'
#!/bin/sh
case "$1 $2" in
  "release view") exit 1 ;;
  "release create") [ -z "$REFUSAL" ] || { echo "$REFUSAL" >&2; exit 1; } ;;
  "api repos/o/r/git/ref/heads/dev") echo "$TIP" ;;
  *) echo "unexpected: gh $*" >&2; exit 2 ;;
esac
EOF
  chmod 755 bin/gh
  local file
  for file in .apk -linux-x86_64.tar.gz -windows-x86_64.zip -macos-arm64.tar.gz; do
    : >"files/cartouche-0.3.0-beta.1$file"
  done
  : >changelog.md
  job_of publish | run_of Publish >step.sh
  status=0
  out=$(PATH="$dir/bin:$PATH" BRANCH=$1 TIP=$2 REFUSAL=${3:-} VERSION=0.3.0-beta.1 GH_REPO=o/r \
    GITHUB_SHA=built bash -e step.sh 2>&1) || status=$?
}
refusal="HTTP 403: Resource not accessible by integration (https://api.github.com/repos/o/r/releases)"

a_beta_refused_after_dev_moved_on_ends_green_with_a_notice() {
  publish dev newer "$refusal"
  expect "the job is green" 0 "$status"
  expect_in "it says so" "::notice::v0.3.0-beta.1 is not published: dev has moved on" "$out"
  expect_in "what GitHub said stays in the log" "$refusal" "$out"
  publish dev newer "HTTP 404: Not Found (https://api.github.com/repos/o/r/releases)"
  expect "the other answer GitHub documents" 0 "$status"
}

a_beta_refused_while_dev_did_not_move_stays_red() {
  publish dev built "$refusal"
  expect "the job fails" 1 "$status"
  expect_not_in "no notice" "::notice::" "$out"
}

another_failure_of_a_publication_stays_red() {
  publish dev newer "HTTP 502: Bad Gateway (https://api.github.com/repos/o/r/releases)"
  expect "another error fails, even when dev moved" 1 "$status"
  expect_in "it is shown" "HTTP 502" "$out"
  publish main newer "$refusal"
  expect "a release refused on main fails" 1 "$status"
  publish dev built
  expect "a publication that works is green" 0 "$status"
}

# The step of release.yml, with a `gh` for a dev whose head is `tip`, main behind it.
# release <commit> <workflows of the commit> <workflows of the head>; sets `status`, `out`, `calls`.
release() {
  dir=$(mktemp -d "$work/release.XXXXXX")
  cd "$dir" || exit 1
  mkdir bin
  cat >bin/gh <<'EOF'
#!/bin/sh
echo "$*" >>calls
case "$*" in
  *git/ref/heads/dev*) echo "$TIP" ;;
  *git/ref/heads/main*) echo behind ;;
  *contents/.github/workflows?ref="$TIP"*) printf '%s\n' "$HEAD_FILES" ;;
  *contents/.github/workflows?ref=*) printf '%s\n' "$COMMIT_FILES" ;;
  *compare/behind...*) echo ahead ;;
  *compare/*) echo ahead ;;
  *"-X PATCH"* | "workflow run "*) ;;
  *) echo "unexpected: gh $*" >&2; exit 2 ;;
esac
EOF
  chmod 755 bin/gh
  job_of release release.yml | run_of "Move main forward" >step.sh
  status=0
  out=$(PATH="$dir/bin:$PATH" COMMIT=$1 COMMIT_FILES=$2 HEAD_FILES=$3 TIP=$(printf 'f%.0s' {1..40}) \
    GH_REPO=o/r GITHUB_REF=refs/heads/dev bash -e step.sh 2>&1) || status=$?
  calls=$(cat calls)
}
older=$(printf 'a%.0s' {1..40})

a_release_of_an_older_commit_with_other_workflows_is_refused_at_the_start() {
  release "$older" $'ci.yml 111\nrelease.yml 222' $'ci.yml 333\nrelease.yml 222'
  expect "it fails" 1 "$status"
  expect_in "it says what to do" "Release the head of dev" "$out"
  expect_not_in "main does not move" "PATCH" "$calls"
  expect_not_in "nothing is built" "workflow run" "$calls"
}

a_release_with_the_workflows_of_dev_goes_on() {
  release "$older" $'ci.yml 111' $'ci.yml 111\nrelease.yml 222'
  expect "an older commit with no file of its own is released: $out" 0 "$status"
  expect_in "main moves" "sha=$older" "$calls"
  release dev 'ci.yml 111' 'ci.yml 111'
  expect "the head of dev is released: $out" 0 "$status"
  expect_in "it is built" "workflow run ci.yml --ref main" "$calls"
}

# --- the APK of phones --------------------------------------------------------------------------

phone_apk() { "$root/tools/android-phone-apk.sh" "$@"; }
# fake_apk <apk> <processor>...: a zip with a library for each processor.
fake_apk() {
  local out=$1 abi tree
  shift
  tree=$(mktemp -d "$work/tree.XXXXXX")
  for abi in "$@"; do
    mkdir -p "$tree/lib/$abi"
    echo made-up >"$tree/lib/$abi/libmade_up.so"
  done
  (cd "$tree" && zip -q -0 -r "$out" lib)
}

an_apk_with_another_processor_is_refused() {
  dir=$(mktemp -d "$work/abi.XXXXXX")
  fake_apk "$dir/phone.apk" arm64-v8a
  phone_apk --check "$dir/phone.apk" >/dev/null 2>&1 || fail "an APK for phones is refused"
  local other out status
  for other in x86_64 x86 armeabi-v7a; do
    fake_apk "$dir/$other.apk" arm64-v8a "$other"
    status=0
    out=$(phone_apk --check "$dir/$other.apk" 2>&1) || status=$?
    expect "with $other it fails" 1 "$status"
    expect_in "it names $other" "lib/$other/" "$out"
  done
  fake_apk "$dir/none.apk" x86_64
  if phone_apk --check "$dir/none.apk" >/dev/null 2>&1; then fail "an APK without arm64-v8a is accepted"; fi
}

# On a real APK, signed with a throwaway debug key where the packager keeps its own.
the_published_apk_is_for_phones_only() {
  local sdk=${ANDROID_HOME:-} tools platform
  if [ ! -d "$sdk/build-tools" ] || ! command -v keytool >/dev/null; then
    [ -z "${CI:-}" ] || fail "no Android SDK on this runner"
    echo "skipped, it needs ANDROID_HOME and keytool: $current"
    return
  fi
  tools=$sdk/build-tools/$(ls "$sdk/build-tools" | grep -E '^[0-9.]+$' | sort -V | tail -n 1)
  platform=$(ls -d "$sdk"/platforms/android-*/android.jar | sort -V | tail -n 1)
  dir=$(mktemp -d "$work/phone.XXXXXX")
  cd "$dir" || exit 1
  export CARGO_TARGET_DIR=$dir/target
  mkdir -p target/android
  keytool -genkeypair -keystore target/android/debug.keystore -storepass android -keypass android \
    -alias androiddebugkey -keyalg RSA -keysize 2048 -dname CN=test >/dev/null 2>&1
  cat >AndroidManifest.xml <<'EOF'
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.example.empty"
  android:versionCode="3001" android:versionName="0.1.0">
  <uses-sdk android:minSdkVersion="28" android:targetSdkVersion="35" />
</manifest>
EOF
  "$tools/aapt2" link -o both.apk --manifest AndroidManifest.xml -I "$platform" || fail "no APK to start from"
  fake_apk "$dir/both.apk" arm64-v8a x86_64
  local out
  out=$(phone_apk both.apk phone/app.apk "$tools" 2>&1) || fail "no APK for phones: $out"
  expect "only the library of phones" "lib/arm64-v8a/libmade_up.so" "$(unzip -Z1 phone/app.apk 'lib/*' | grep -v '/$')"
  expect_in "it prints the size" "phone/app.apk: $(du -h phone/app.apk | cut -f1)" "$out"
  "$tools/apksigner" verify phone/app.apk >/dev/null 2>&1 || fail "it is not signed"
  "$tools/zipalign" -c -P 16 4 phone/app.apk >/dev/null || fail "it is not aligned"
  # What a phone compares before it takes an update: the name and the version's code.
  expect "the same app, the same version" "$("$tools/aapt2" dump badging both.apk | grep '^package:')" \
    "$("$tools/aapt2" dump badging phone/app.apk | grep '^package:')"
  expect "the APK for the emulators keeps both" 2 "$(unzip -Z1 both.apk 'lib/*.so' | wc -l)"
}

# uploaded <name>: the path the android job gives to the artifact of this name.
uploaded() {
  job_of android | awk -v name="name: $1" '
    { sub(/^ +/, "") }
    $0 == name { on = 1; next }
    on && /^path: / { print $2; exit }'
}

android_sign_is_given_the_apk_of_phones_and_nothing_else() {
  expect "what is signed" "target/apk/phone/*.apk" "$(uploaded cartouche-debug-key-apk)"
  expect_in "it takes that artifact" $'name: cartouche-debug-key-apk\n' "$(job_of android-sign)"
  expect "the APK for both processors stays, for emulators" "target/apk/*.apk" \
    "$(uploaded cartouche-debug-key-apk-emulator)"
  grep -q '^tools/android-phone-apk.sh ' "$root/tools/android-build.sh" || fail "the build makes no APK for phones"
}

scenarios=(
  version_counts_feat_and_fix_since_the_last_tag
  a_breaking_change_moves_the_major_from_1_0
  without_a_release_the_versions_count_from_0_0_0
  a_rerun_on_main_after_the_release_publishes_nothing
  release_as_raises_the_minor
  release_as_below_the_computed_version_fails
  a_later_release_as_replaces_a_wrong_one
  a_release_as_below_an_existing_prerelease_is_refused
  two_builds_in_a_row_have_rising_codes
  a_release_is_above_its_betas_and_under_the_next
  the_emulators_release_is_not_a_version
  changelog_groups_notes_by_area
  changelog_fails_when_a_note_cannot_be_read
  a_note_from_an_outside_author_is_not_used
  the_changelog_of_a_beta_counts_from_the_last_release
  publish_takes_only_the_shape_its_branch_gives
  each_version_keeps_its_last_ten_betas
  the_signing_job_runs_nothing_of_ours_nor_of_a_stranger
  a_wrong_certificate_stops_the_publication
  an_apk_with_another_processor_is_refused
  the_published_apk_is_for_phones_only
  android_sign_is_given_the_apk_of_phones_and_nothing_else
  a_beta_refused_after_dev_moved_on_ends_green_with_a_notice
  a_beta_refused_while_dev_did_not_move_stays_red
  another_failure_of_a_publication_stays_red
  a_release_of_an_older_commit_with_other_workflows_is_refused_at_the_start
  a_release_with_the_workflows_of_dev_goes_on
)
if [ $# -gt 0 ]; then scenarios=("$@"); fi
for current in "${scenarios[@]}"; do
  # A scenario runs in a subshell, so that its `cd` stays there: its failures are its status.
  # shellcheck disable=SC2030,SC2031
  if (failures=0; cd "$work" && "$current"; exit "$failures"); then
    echo "ok: $current"
  else
    echo "FAILED: $current" >&2
    failures=$((failures + 1))
  fi
done

[ "$failures" = 0 ] || { echo "$failures scenario(s) failed." >&2; exit 1; }
echo "All scenarios passed."
