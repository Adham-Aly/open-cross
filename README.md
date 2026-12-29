# OpenCross

**A simple way to open Windows games and apps on your Mac.**

OpenCross is for Macs with Apple silicon. There is no virtual machine to set up and no copy of Windows to buy. What you add becomes a card with a **Play** or **Open** button, and an ordinary Mac app you can open from Spotlight.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/library-dark.webp">
  <img alt="The OpenCross library: cards for games and apps, each with a Play or Open button" src="assets/readme/library-light.webp">
</picture>

## What it does for you

- **Few questions.** Drop a folder, an archive or an installer on the window. OpenCross looks for the program in it, and asks when several could be meant.
- **Help when something goes wrong.** OpenCross can fetch missing Windows components. When a program does not start, it looks for the reason, tries other settings and keeps what helped.
- **Programs are shut off from your files.** Each one sees its own files, the folders you share with it and parts of macOS, nothing else of yours.
- **Your saves are looked after.** Updates and Undo are made to keep them. Before you delete a program you see exactly what goes, and can keep a copy of your saves.
- **You can add Steam.** OpenCross sets it up, and the games you install there are shown in your library.

## Get it

You need a Mac with Apple silicon, macOS 26.6 or later, and about 3 GB of free disk space, plus the space for your programs.

1. Download `OpenCross.zip` from the [latest release](https://github.com/adham-aly/open-cross/releases/latest) and unzip it.
2. Move OpenCross to your Applications folder and open it.
3. Press **Get Started**. OpenCross downloads the part that runs Windows programs, once: 295 MB on macOS 27, 284 MB on macOS 26.

Each time you open OpenCross, and once a day while it stays open, it looks for a newer version on its GitHub page. When there is one, it tells you, and **Update Now** stays at the foot of the window until you have it. It installs nothing before you say so.

**Something does not work?** Please open an [issue on GitHub](https://github.com/adham-aly/open-cross/issues). **Copy Report…** in the app gives you the details to paste.

## Add a game or app

| You have | What happens |
|---|---|
| Its whole folder. This works best | You are asked once which program starts it, if there are several |
| An archive: `.zip`, `.7z`, `.rar`, `.lzh` or `.lha` | The same. Passwords and archives in several parts work too |
| An installer (`.exe`, `.msi`) or a disc image (`.iso`) | The installer opens, and OpenCross adds what it installs |
| A single `.exe`, `.bat` or `.cmd` | It is added, together with the files beside it |
| A game on Steam | Choose **Add Steam** and sign in |

What you add is copied, so you can delete the original. To give a program a missing file, a mod or a newer version, drop it on the program's card.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/add-dark.webp">
  <img alt="The start page: drop a folder, an archive or an installer" src="assets/readme/add-light.webp">
</picture>

## If something does not work

- **It does not start.** OpenCross says what it found and what you can try, for example **Add the Missing File…**
- **It starts but looks wrong.** Choose **Try a Fix…** in its details. It changes one thing at a time, and **Undo All** takes everything back.
- **It runs slowly.** Turn off **High resolution** in its details. It is on for every program you add.
- **Steam takes long the first time.** It updates itself first, which takes a few minutes. Sometimes it gets stuck. OpenCross then closes it and opens it again once by itself, and if that does not help, it asks you what to do.
- **Still no luck?** Choose **Copy Report…**, read it, and paste it into an [issue](https://github.com/adham-aly/open-cross/issues). It leaves out your user name and the name of your Mac. No report is ever sent by itself.

## Good to know

- Most programs open in a normal window with the red, yellow and green buttons. If green is gray, try Command-Return. Some old games always take the whole screen; close them in their own menu or with Command-F4 (on a laptop with fn).
- Command-Q, Command-H and Command-M do nothing in Windows programs. Quit with the red button, on the Dock icon, or with **Stop** in OpenCross.
- Online games may ban accounts for playing this way. Use a spare account.
- OpenCross is not a virus scanner. A program cannot read your other files, but it can use the internet and the clipboard. Only open programs you trust.

## Your files

| Folder | Holds |
|---|---|
| `~/OpenCross` | Each program's documents and some of its saves, and Steam's games |
| `~/Library/Application Support/OpenCross` | The programs with everything else they save, and the Windows engine |
| `~/Applications/OpenCross Apps` | The Mac app of each program |

**Back up** the first two, and the Steam folder if you moved it, while all Windows programs are closed.
**Delete…** on a program deletes its saves too, for good. **Save a Copy of My Saves…** in the same window keeps them.
**To remove OpenCross,** choose Settings, **Delete OpenCross’s Data…**, then move the app to the Trash. Your documents and saves stay unless you tick the box.

## Build it yourself

Install Xcode 27.2 and [Rust](https://rustup.rs) 1.98 or later with rustup, open a new Terminal window, then:

```sh
git clone https://github.com/adham-aly/open-cross.git && cd open-cross
tools/bootstrap.sh    # checks the tools and fetches the compiler for the small Windows helper
tools/bundle.sh       # builds dist/OpenCross.app
```

The first run needs the internet and about 3 GB, all inside this folder. [AGENTS.md](AGENTS.md) explains the code, the tests and the rules for changes.

## Licence and thanks

OpenCross is under the [MIT licence](LICENSE), © 2026 OpenCross contributors.

It would not exist without [Wine](https://www.winehq.org), which runs the Windows programs, and [Mach9](https://github.com/athei/mach9) by Alexander Theißen, the build of Wine for Apple silicon that OpenCross downloads. Inside Mach9, [FEX](https://github.com/FEX-Emu/FEX) translates Intel code, and DXMT, mtld3d, Mullion, vkd3d-proton and Mesa draw the graphics. OpenCross belongs to none of these projects; please report its faults here, not there. [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) names all software by others, with its licences.

OpenCross is not connected to Microsoft, Valve or Apple. Windows, Steam and Mac are trademarks of their owners.
