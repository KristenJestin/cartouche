# AGENTS.md — Cartouche

Instructions for any coding agent working in this repository. `CLAUDE.md` is a symbolic link to
this file: there is one contract, not two that drift apart.

## Project overview

Cartouche plays Game Boy Advance and Nintendo DS games on Android, Linux, Windows and macOS. It is
written in Rust, with one interface for every platform. Android comes first when something has to
give.

- **The interface** is drawn with Rune (`github.com/anomalyco/rune`, pinned to a commit).
- **The core is separate from the interface.** Games, saves, library, layouts and emulation live in
  crates that do not know Rune, so that the interface could be replaced.
- **The emulators** are libretro cores loaded at run time through the C ABI: mGBA for the GBA,
  melonDS DS for the DS. Their binaries are pinned by sha256 and never committed.
- **The library** comes from a source behind one narrow trait: list the games, fetch a game or a
  cover, list, fetch and send saves. **RomM** is the first source; our own server replaces it later.

## Rules of the product (the review sends back what breaks them)

- **The player never chooses an emulator.** No core picker, no BIOS setting. melonDS DS always runs
  with its built-in system files.
- **Going back never erases anything.** Every save is a new entry; the current position is kept
  before going back. Nothing overwrites the only good copy.
- **Every write of a save is atomic**, and a DS save is written only once the game has finished
  writing it. A half-written save looks corrupt to the game.
- **A game always plays from a local file.** Without network everything already on the device works.
- **No RomM type, id or address outside the RomM module.** Our own ids come from the game's hash.
- **Platform code stays in the platform modules** (audio, files, gamepad, paths), behind small
  traits. Every feature builds for the four systems.
- **A gamepad works everywhere**, Android included, with the same mapping code. Touch buttons hide
  while one is connected.
- **Colours, sizes, type and strings live in one place each.** The visual reference is the "Étagère"
  direction. The interface is in English.

## Principles

1. **Think before coding.** State assumptions. If the code and the issue disagree, the issue wins;
   if the issue is wrong, say so instead of quietly deviating.
2. **Simplicity first.** The minimum code that solves the problem; no abstraction for single use, no
   option nobody asked for.
3. **Surgical changes.** Every changed line traces to the task. Mention unrelated problems, do not
   fix them.
4. **The failing test first.** Every scenario of the issue gets a test named after it. See it fail,
   then make it pass.

## Code style

- Rust 2024, `cargo fmt`, `cargo clippy --all-targets -- -D warnings` clean.
- Code, comments, docs, issues and commits are in English. A comment says why, not what.

## Testing

- **No real game, BIOS or save in the repository, the tests or CI.** Tests use a fake core, homebrew
  written for the test or made-up bytes, and temporary folders.
- Tests never reach a real server: RomM is a fake local server.
- What only a real device shows (smoothness, sound, a real gamepad) is said to be unverified until
  someone tried it.

## How the work is organised

| Who | What |
|---|---|
| The maintainer | decides what is built, tries the betas |
| The lead agent | writes the issues, launches the developing agents, reviews and merges their pull requests, never hides a failure |
| Developing agents | one issue each: the failing test, the code, the checks, a pull request; they never merge |
| CI | checks every pull request |

- **An issue stands alone**: what, where, how to verify, the base branch; no local path. Every issue
  has a milestone: a version, or `Feedback` for every bug and idea reported.
- **`dev` is the integration branch** and the default one. `main` holds released versions.

## Git and pull requests (non-negotiable)

- Never commit or push on `main` or `dev` directly: a branch `feat/<n>-<topic>` or
  `fix/<n>-<topic>`, from `origin/dev`. No force-push of published history, no `--no-verify`.
- Commits: `<type>(<scope>): <subject>`, 72 characters at most, lowercase start, no final period.
  Types: feat, fix, refactor, test, docs, chore, build, ci, perf. Scopes: `core`, `emu`, `saves`,
  `library`, `romm`, `gui`, `input`, `audio`, `android`, `desktop`, `repo`, `ci`.
  `tools/commit-message.sh` is the judge. Once per clone: `git config core.hooksPath .githooks`.
- **No robot trailer**: no `Co-Authored-By` of an agent, no "Generated with".
- Pull requests are merged by squash. The description is in the first person as the maintainer, holds
  a `Note:` line when the player can see the change, and ends with `Closes #<n>`.
- A body with backticks goes through a file: `--body-file`.

## Security and privacy

- No server address, user name, game list, save or personal device in the repository, an issue, a
  pull request or a commit. Examples use invented data. Say "a real phone".
- A token lives only in the system's secure storage and in requests; never in a log, a `Debug`, a
  panic or an output.
- **A permission denial is never worked around**: do what remains, say what was refused.

## Working on a machine

- **Never open a window on the maintainer's screens** and never play sound on the real output: a
  headless nested compositor and a null output, or not at all.
- No artificial load. Heavy builds run on CI, or one at a time at low priority (`nice -n 19`).
- Worktrees, logs and scratch files live outside the clone.

## When done

Run `cargo fmt --check`, clippy and the tests, and report the real output. If something fails, say
so; do not claim green.
