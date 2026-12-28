# AGENTS.md

For everybody who changes this repository, people and coding agents.
**This file has exactly 100 lines, and every edit keeps it at 100: whoever adds a line removes one. `wc -l AGENTS.md` shows it.**
**Nothing here may be stale.** Whoever changes something that this file describes corrects it in the same change.

## What OpenCross is

A macOS app for Macs with Apple silicon that runs Windows programs and games through Mach9, a ready-made build of Wine by another developer.
The guiding principle, for every flow:

> opencross tries figuring it out on its own - and if it can't figure it out, the user is clearly - and with high quality UX experience - asked to explicitly make choices and help troubleshoot and fix things

- **Try first**, in safe steps, with a short visible note. **Then ask well**: what happened, what was tried, a few concrete choices, the likeliest marked.
- Never a dead end, a silent failure or a bare error. Keep what worked for that program, and never ask the same thing twice. Always leave a way back. Only the main program of a folder is always asked for.
- Prefer quality, simplicity and robustness over quick work. Fix failing and flaky tests when you see them, whoever caused them.

## Layout

- `brand.toml`: name, bundle IDs, folders, version and the oldest macOS. Code takes them from there.
- `crates/oc-model`: the types all crates share, every path (`paths.rs`), the error codes, and the core's words for people (`messages.rs`).
- `crates/oc-inspect`, `oc-archive`, `oc-shell`: what a file is; archives, folders and discs; Windows icons, shortcuts and registry files.
- `crates/oc-engine`: the only code that knows Wine's and Mach9's variables, files and rules. `oc-sandbox`: the cage of every Windows program.
- `crates/oc-bottles`: the data on disk, saves, deleting. `oc-install`: every change to Windows files, as one transaction.
- `crates/oc-help`: components, fixes, warnings, the report. `oc-recover`: why a program did not start, what to try, the move to a newer engine.
- `crates/oc-fetch`: downloads checked by hash. `oc-proc`: processes, windows, facts about this Mac. `oc-steam`, `oc-launchers`: Steam's files, our Mac apps.
- `crates/oc-app`: the service behind the interface. `oc-ffi`: its thin layer for Swift, without logic. `oc-bindgen`: writes the Swift bindings.
- `crates/oc-testkit`, `oc-ffi-testing`, `bins/oc-fake-wine`: only for tests. They hold the stand-in for the engine, called `fake`.
- `bins/opencross-helper` starts and watches programs, `opencross-launcher` is the program inside each Mac app, `ocx` is the command line for developers.
- `app/`: the interface in Swift, its words in `Strings*.swift`. Generated, never edited by hand: `CoreBindings`, `opencrossFFI`, `Support/Brand.swift`.
- `win/`: `oc-runner.exe`, which works inside Windows for installers and for games that run, and test programs, in C. `third_party/`: copied code, each part with its licence.
- `tools/`: everything you run. `tools/e2e/`: tests of the whole app. `test-programs/LIST.md`: where the real programs for tests come from.

## How it works

- A **bottle** is the private Windows of one program: `bottle.toml` and numbered folder trees, `trees/<n>`. People never see the word.
- The live tree is never changed by an install. Work happens in an APFS clone, one atomic write of `bottle.toml` switches to it, and Undo goes back. An install counts when the files of the registry hold the last mark of `oc-runner.exe`, however the engine ended. If not, it is done once more in a new tree.
- Opening: the Mac app of a program becomes the helper, which puts itself into the sandbox and then becomes the engine, all in one process. macOS takes that for an app in `faces/`, which has the program's name and icon.
- A watcher outside the sandbox reads the log and sees how the start went. When it fails, it tries up to two changes and keeps what helped. A game that fills the screen by itself is sent into a window (`cover.rs`).

## Commands

You need Xcode 27.2, Rust 1.98 or later installed with rustup, and 15 GB of free disk. All build files stay in this folder.
- `tools/bootstrap.sh`: once. It checks the tools and fetches the Windows compiler. `--engine all` also fetches both engines, for tests on them.
- `tools/ffi.sh`: builds the core for Swift and its bindings. Run it before the first Swift check and after every change in Rust that Swift uses.
- `tools/check.sh -p <crate>`: format, code rules, clippy and tests of a crate. `--all`: everything, on the stand-in.
- `tools/check.sh --swift`: the interface, with a picture of every screen in `.build/snapshots/check/`. Look at those of what you changed.
- `tools/e2e/run.sh life`: one scenario on the stand-in. `--list` names all, `--all` runs all. `--engine real` takes this Mac's engine, `--engine 0.4.0` that one.
- `tools/e2e/run.sh --programs`: real programs on the real engine. Their files have to be in `test-programs/`.
- `tools/e2e/damage/run.sh`: kills processes at any moment. `--full-disk` and `--by-hand` are the other kinds. For every change to data on disk.
- `tools/e2e/app/walk.sh start --fake`, then `help`, then `stop`: the real interface, unseen, obeying commands. It takes no mouse, keyboard or screen.
- `. tools/env.sh <name>` comes before your own `cargo` or `swift`, `ocx` too: it keeps caches, home folder and app data inside this folder.
- `tools/bundle.sh`: builds and checks `dist/OpenCross.app` and its zip, signed ad hoc. `OC_DIST=<folder>` puts them elsewhere.
- `tools/space.sh` shows disk use. `tools/clean-run.sh <name>` stops what still runs from `.run/<name>` and deletes that folder.

## Rules for code

- Every path comes from `oc_model::Layout`. Nothing goes to the system's temporary folder, where Windows programs can write.
- Files from people and from Windows programs are untrusted: limit sizes, check names, follow no link, never build shell text from them.
- Errors are `OcError` with a `Code`, and `messages.rs` gives each a title, a sentence and what to do next.
- Words in the app: short, plain, American spelling. Never bottle, prefix, Wine, tree or exit code. No exclamation marks, no blame.
- Every control has a label, works with the keyboard, and is right in light, dark, increased contrast and at the largest text size.
- Warnings are errors. Comments say why, not what. Everything runs on the macOS that `brand.toml` names: `tools/macos_check.py` checks what is built.
- Reproduce a fault first the way a person meets it, in the app or through `ocx`. Then write the test that fails, then the cure.
- A new dependency needs a reason, a licence that fits ours (MIT), and a place in the root `Cargo.toml`. The bundle lists its licence by itself.

## Rules that keep a person's data safe

- **Nobody loses a save.** Undo, updates, repairs and a new engine keep them. Only deleting removes them, after a window has shown what goes.
- Deleting code proves first that a thing is ours, removes links without following them, and finishes at the next start when it was killed.
- Never change or delete the original download, folders the person shares with a program, a Steam folder without our mark, or other files outside ours.
- Files that programs control are opened only through `oc_bottles::safe_fs`, our own TOML files only through `oc_bottles::files`: old or new, never half written.
- The app, the helper and `ocx` write at the same time. Change `bottle.toml` only through `Store::update`, and a tree only under the bottle's lock.
- Every later version opens the data of every released one. New fields get a default, and no old field changes its meaning.
- Every Windows program runs in the sandbox, also in tests and installers. If the sandbox cannot be set up, nothing starts.
- The report leaves out names of the person and the Mac, arguments and addresses, and so does the copy of a log that Show Log opens. OpenCross never sends it, nor anything else about anybody.
- **Tests never use the real `~/OpenCross`, `~/Library` or `~/Applications`:** `OPENCROSS_HOME` names a folder in `.run/`. They stay behind the person's windows.

## The two engines

- Mach9 0.9.0-rc.1 on macOS 27, Mach9 0.4.0 on macOS 26.6 and later 26. The app chooses, and nobody is asked. Try a change that touches the engine with both.
- One table decides: `crates/oc-engine/data/engines.toml`, with addresses, hashes and what each engine can do. `tools/engines.py version` answers for this Mac.
- After an update of macOS or the app, bottles move to the newer engine: on a copy, which has to prove itself first. They never move back.
- The engine is used as published: never change it, sign it again or write into its folder. The app downloads it from its developer's release page.
- **Wine, FEX and DXMT do not accept code written by AI. Nothing made with an agent may be sent to them:** no patch, no merge request, no report.
- Stop a session with SIGTERM to its server, which saves the registry. `wineserver -k` can lose it. The app's threads block signals and whatever they start inherits that, so the helper lifts it before it becomes the engine. The scenarios start `ocx` with them blocked, too. Programs log into a file that is open for reading too.
- 0.4.0 has no Mullion, which is our Alternative graphics. On a Mac with macOS 27, `--engine 0.4.0` runs it too.
- Direct3D 12 is only for 64-bit programs, and Compatible graphics have none. `d3d12.dll` stays there without a device, because Unity 6 ends when it is missing.
- Steam can hang at its first start, a fault of the engine. The helper then closes it and opens it again, once.
- Also broken in 0.9.0-rc.1: Paint.NET 5 (Direct2D), OpenTTD at some window widths, Unigine Valley with OpenGL. PowerShell is an empty stand-in, so we switch it off. In both, a key stays held when another Mac app comes to the front before its release: the watcher lets go of it. In both, and by its source in 0.9.0, a call from Windows back into a 64-bit program can spoil its arithmetic on an M4: `afp` in `engines.toml`.
- Never possible: Windows drivers, kernel anti-cheat, 16-bit programs. `crates/oc-help/data/` lists programs known not to work, and Windows components with hashes.

## Release

1. Set the version in `brand.toml` and the root `Cargo.toml`, run `cargo update --workspace --offline` and `tools/ffi.sh`, write `tools/release/notes/<version>.md`.
2. Run `tools/check.sh --all`, then `tools/e2e/run.sh --all`, `--programs` and the damage tests with `--engine 0.9.0-rc.1` and with `--engine 0.4.0`.
3. `tools/release/make.sh` builds the app, signs it, has it checked by Apple and puts it into `dist/release/`. What it needs: `tools/release/SIGNING.md`. `tools/release/test.sh <app>` tries an update of it from a feed on this Mac.
4. Commit, tag `v<version>`, and publish what `make.sh` names as the latest release. Every app looks there each time it opens and offers what is newer than itself: `OpenCross.zip`.
5. Never move or delete a released tag: the scenario `upgrade` builds that version and opens its library with the new one.
6. Logs, keys, personal names, home folders and Windows programs never go into a commit or a release. Only the app's signature names whose certificate it is. The workflow on GitHub only builds.
