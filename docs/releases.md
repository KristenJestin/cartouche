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
  compared with the one GitHub gives, and Android installs it. The first time, Android asks to allow
  Cartouche to install apps, then to confirm.
- After that, from Android 12 on, it installs without Android's window (`USER_ACTION_NOT_REQUIRED`):
  an app may do so for itself, whoever installed it first, as long as it targets a recent Android.
  Each Android raises that number: with 35 it holds up to Android 17. Android has the last word: when
  it wants its window, and on Android 9 to 11 always, the app opens it once.
- Android stops the app to replace it, and does not let it open again by itself. A silent
  notification says that it is up to date and opens it. From Android 13 on it has to be allowed: the
  app asks once, at the first "Install". Refused, all the rest is the same.
- While a game is played nothing is offered nor installed: it waits for the end of the game, whose
  save is then written. Once Android installs, no game starts until it is done.
- An installation cut short is cleared at the next launch, and the version is offered again.
- The games and saves are not touched: Android replaces the program and keeps the app's files.
- "Get the betas" is on when a beta was installed, off when a release was.

`tools/android-update-test.sh` does all of it on an emulator without a window, by hand, with the APK
for both processors (`target/apk`): the emulator is x86_64.

## On a computer

One archive per system: unpack it where you like and start `cartouche` from its folder. The `cores`
folder must stay beside the program.

On Linux, `install.sh` installs a version, and updates it when run again (README). It takes the Linux archive of a release, checks it against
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

### The app updates itself there too

It looks for a newer version as on Android, with the same line and the same "Get the betas". A build
is told its version by `tools/desktop-archive.sh`; any other says nothing.

- **"Update"** where the app may replace its folder: on Linux the one `install.sh` made, on Windows an
  unpacked archive to which nothing was added. The archive is downloaded, compared with the size and
  the SHA-256 GitHub gives, unpacked beside the program and checked (the program, both emulators), then
  put in place as a whole, never during a game. "Restart" closes and opens the app; without it the next
  launch is the new version.
- **"Open its page"** everywhere else: macOS, whose system stops each new program that is not signed,
  and any folder that cannot be written, that a package or a build made, or that holds something else.

The version before is kept until the new one has shown its first image. Stopped in the middle:

- **Linux**: the two folders are exchanged in one call of the system (`renameat2`), so there is always a
  whole version in place. A file system that cannot do it (some network ones) refuses and nothing
  changes: `install.sh` updates there. The app does not touch the menu entry and the icon.
- **Windows**: each entry of the folder is renamed, `cartouche.exe` last. Stopped before, the version
  that was there puts its emulators back when it starts. Stopped between the last two renames there is
  no `cartouche.exe` but a `cartouche.old.exe` beside it: started, it takes its place back.

A new file at the top of an archive has to be known by the app (`OURS` in
`crates/cartouche-app/src/platform/folder.rs`), or the version that has it does not update itself.

## Licences

Every APK (`assets/licenses`) and archive (`licenses`) carries the texts of the AGPL-3.0 (Cartouche),
the MPL-2.0 (mGBA) and the GPL-3.0 (melonDS DS), and links to the sources of each.
