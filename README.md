# Cartouche

Play your own Game Boy Advance and Nintendo DS games, on Android, Linux, Windows and macOS. One app,
in Rust: covers, one tap to resume, and saves that are never lost.

- **No emulator to set up.** mGBA (GBA) and melonDS DS (DS) are inside, already configured.
- **One timeline of saves per game**, each with its time and a picture. Going back to one never
  erases anything.
- **Your games come from your own library**: files on the device, or a RomM server.

Cartouche ships no game, BIOS or firmware, and does not help find them.

Work in progress: see the issues. Agents read `AGENTS.md`.

## Installing

The [releases](https://github.com/KristenJestin/cartouche/releases) have an APK for arm64 phones with Android 9 or newer,
and an archive for Linux, Windows and macOS. The app says when a newer version is out and updates
itself, except on macOS, where it opens the page of the version. `docs/releases.md` says what
each system needs and how a version is made.

On Linux (x86_64), one command installs Cartouche for your user, without root, with its entry in the
applications menu; run again, it updates too:

```
curl -fsSL https://raw.githubusercontent.com/KristenJestin/cartouche/dev/install.sh | sh
```

It takes the newest release, or the newest beta while there is none. Options go after `sh -s --`:
`--channel stable` or `beta`, `--version X.Y.Z[-beta.N]`, `--uninstall` (your games and saves stay).
`PREFIX=/some/where` before `sh` installs elsewhere than `~/.local`.

## Building

`cargo run` opens the app on Linux, Windows and macOS; on Linux it needs `libudev-dev`, for the
gamepads. `tools/android-build.sh` makes the Android APKs, the published one for arm64 and one with
x86_64 too for emulators; it says what it needs. `tools/fetch-cores.sh` fetches the emulators pinned in
`tools/cores.txt`; `cargo test -- --ignored` then tries them.

`cargo run -- path/to/a-game.nds` plays a game at once, with the mouse as the stylus and these keys, by
their place on a QWERTY keyboard: the arrows, X and Z for A and B, S and A for X and Y, Q and W for L
and R, Enter for Start, Backspace or the right Shift for Select, Escape to pause. A gamepad plays too,
each button doing what is written on it (without letters, what the console's button at the same place
does): its middle button, or Select and Start together, pauses, and on the DS its right stick moves the
stylus, which touches while the stick is pressed. "Change the keys"
changes all of them.

## Licence

[AGPL-3.0](LICENSE). The emulation cores keep their own licences: mGBA is MPL-2.0, melonDS DS is
GPL-3.0.
