# Versions, betas and releases

| Branch | Published | Version (example) |
|---|---|---|
| `dev` | a beta for every merge whose `verify` is green | `0.3.0-beta.12` |
| `main` | a release, when the maintainer decides | `0.3.0` |

Both are GitHub releases of this repository, with one APK and three archives, and are never replaced.
The APK is for phones (arm64-v8a) only, so that an update downloads half as much.
The betas are marked as pre-releases. The release named `cores-1` is not a version: it keeps the
emulators the builds are made with, and no script nor the app takes it for one.

## The version

Computed from the commits (`tools/version.sh`), never typed:

- It counts from the last release, the highest tag `vX.Y.Z`. The `N` of `-beta.N` is the number of
  commits since then.
- Before 1.0 a `feat` or a breaking change moves the minor, anything else the patch. From 1.0 a
  breaking change moves the major.
- A line `Release-As: X.Y.Z` in a commit's body moves the next version up. The newest one counts.

Android orders its versions by a number, the `versionCode` (`tools/version-code.sh`), which always
rises: `(X*10000 + Y*100 + Z)*10000 + slot`, the slot being `3000 + N` for a beta and 9999 for the
release. Android refuses to install a lower one.

A build that is not published says `0.0.0-local`, and looks for no update.

## The notes

`tools/changelog.sh` gathers the `Note:` lines of the pull requests merged since the last release,
by area, then lists every commit.

## How a beta is made

`.github/workflows/ci.yml`, on a push to `dev`:

1. `version` computes the version and the notes.
2. `android` and `archive` build, with no secret. `android` builds the libraries once and leaves two
   APKs signed with a debug key: `cartouche-debug-key-apk`, for arm64-v8a only, which is signed and
   published, and `cartouche-debug-key-apk-emulator`, with x86_64 too, for emulators.
3. `verify` is green once all the checks and builds are.
4. `android-sign` signs the APK with the release key, in the environment `android-sign`, which only
   `dev` and `main` may use. It checks nothing out and runs no script of this repository. The
   certificate must be the one written in the workflow, or the run stops there: a phone only accepts
   an update signed with the key of the app it has. **The key is never replaced.**
5. `publish` makes the release, all its files at once.

A beta can be overtaken: GitHub refuses a workflow's token a release of a commit whose
`.github/workflows` add to or change those at the head of `dev`. When a pull request that changes a
workflow is merged while a run of `dev` builds, `publish` says in a notice that the beta is skipped,
and ends green. The next beta holds its changes.

`beta-cleanup.yml` keeps the last ten betas of each version.

## Making a release

`gh workflow run release.yml --ref dev` moves `main` forward to the head of `dev` (or to an older
commit of `dev` with `-f commit=<full SHA>`), then builds and publishes it. Nobody pushes on `main`.

An older commit whose workflows are not those of the head of `dev` is refused at the start, as
GitHub would refuse to publish it: release the head of `dev`. If a workflow is merged into `dev`
while a release builds, its publication fails: run the release again, for the head of `dev`.

## The Android app updates itself

At launch, and every four hours at most, the app reads the list of releases on GitHub. The request
says nothing but `Cartouche`: no token, no identifier. Without network nothing is said.

- A line offers the newer version. The player presses "Install": the APK is downloaded, its sha256
  compared with the one GitHub gives, and Android's own screen asks to confirm. The first time,
  Android also asks to allow Cartouche to install apps.
- While a game is played nothing is offered nor asked: it waits for the end of the game.
- The games and saves are not touched: Android replaces the program and keeps the app's files.
- "Get the betas" is on when a beta was installed, off when a release was.

`tools/android-update-test.sh` does all of it on an emulator without a window, by hand, with the APK
for both processors (`target/apk`): the emulator is x86_64.

## On a computer

One archive per system: unpack it where you like and start `cartouche` from its folder. The `cores`
folder must stay beside the program. No build updates by itself: a new version is a new archive.

On Linux, `install.sh` does it (README). It takes the Linux archive of a release, checks it against
the SHA-256 GitHub gives for that file, and replaces `~/.local/lib/cartouche` as a whole. The Linux
archive carries the menu entry and the icon (`share/`, from `assets/linux`); for a release made
before it did, the script takes them from `dev`. The macOS archive carries `cartouche.icns`, and the
Windows program holds its icon. All icons are made from `assets/icon/cartouche.svg` by
`tools/icons.py`, and committed. `tools/test-install.sh` tries it against a fake
server.

| System | Needs | At first launch |
|---|---|---|
| Linux x86_64 | glibc 2.38 or newer: Ubuntu 24.04, Debian 13, Fedora 39. The program starts from glibc 2.35, but the DS emulator does not. `libudev`, which systemd brings | nothing |
| Windows x86_64 | Windows 10 or 11 (tried on GitHub's servers only) | "Windows protected your PC": "More info", then "Run anyway" |
| macOS, Apple silicon | built and tried on macOS 15. Intel Macs are not supported | "Apple could not verify…": see below |

The Windows and macOS builds are not signed, which is why both systems warn. On macOS, before the first
launch, in a terminal: `xattr -dr com.apple.quarantine <the unpacked folder>`. Without it macOS refuses
the program, then each emulator, one after the other.

## Licences

Every APK (`assets/licenses`) and archive (`licenses`) carries the texts of the AGPL-3.0 (Cartouche),
the MPL-2.0 (mGBA) and the GPL-3.0 (melonDS DS), and links to the sources of each.
