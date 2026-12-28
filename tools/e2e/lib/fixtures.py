"""The Windows programs scenarios work with: those of win/, for both engines.

On the real engine they behave by their command line, or by an `.args` file beside an installer. The fake engine does not
run Windows code, so for it the same behaviour is written as JSON behind the end of the file.
"""
import dataclasses
import json
import pathlib
import shutil
import struct
import subprocess

FOR_EVER = 600_000  # milliseconds; longer than any scenario
ABSENT = "fx-absent.dll"
# What two programs that need it print when it is there.
FOUND = {"fx-missing-dll": "the DLL is there", "fx-delay-dll": "the added DLL answers"}
# Families whose installers the app runs without showing them.
SILENT_FAMILIES = ("nsis", "inno", "burn")


@dataclasses.dataclass
class Fixture:
    path: pathlib.Path
    arguments: str = ""
    """What the program must be started with to behave as asked. The library sets it after adding."""


class Fixtures:
    def __init__(self, built, folder, fake):
        self._built, self._folder, self._fake = built, folder, fake
        self._count = 0
        self.windowed = set()
        """Installers that show something when they are installed: their own window, or the program they launch."""

    def _copy(self, arch, name, file_name=None):
        self._count += 1
        path = self._folder / str(self._count) / (file_name or f"{name}.exe")
        path.parent.mkdir(parents=True)
        shutil.copyfile(self._built / arch / f"{name}.exe", path)
        return path

    def _behave(self, path, behaviour):
        """On the fake engine only: what running this file does."""
        if self._fake:
            text = json.dumps(behaviour).encode()
            with open(path, "ab") as file:
                file.write(text + struct.pack("<I", len(text)) + b"OCFAKE01")

    # ---- programs ----

    def hello(self, arch="x64", closes_after=None, file_name=None):
        """A normal program with a window. It closes by itself after so many seconds, else never."""
        path = self._copy(arch, "fx-hello", file_name)
        self._behave(path, _hello(closes_after))
        return Fixture(path, _hello_arguments(closes_after))

    def no_window(self):
        path = self._copy("x64", "fx-nowindow")
        self._behave(path, {"sleep_ms": 300})
        return Fixture(path)

    def crash(self, after=0.3, says=None, arch="x64"):
        """Crashes after so many seconds, without ever showing a window. On the real engine it can say something first, in a
        message box that is gone at once."""
        path, milliseconds = self._copy(arch, "fx-crash"), int(after * 1000)
        self._behave(path, {"sleep_ms": milliseconds, "crash": True})
        return Fixture(path, f'{milliseconds} "{says}"' if says else str(milliseconds))

    def ends_with(self, exit_code):
        """On the fake engine only: closes its window after a moment, with this exit code."""
        path = self._copy("x64", "fx-hello")
        self._behave(path, {"window": True, "sleep_ms": 3000, "exit": exit_code})
        return Fixture(path)

    def last_word(self, seconds, text):
        """Shows a window for so many seconds, writes a text into the registry and is gone in the same moment."""
        path = self._copy("x64", "fx-last-word")
        value = {"key": "HKCU\\Software\\Fx Last Word", "name": "word", "value": text}
        self._behave(path, {"window": True, "sleep_ms": int(seconds * 1000), "registry": [value]})
        return Fixture(path, f"{int(seconds * 1000)} {text}")

    def console(self):
        """Prints something and ends. Without orders the hostile program only looks at its own folder."""
        path = self._copy("x64", "fx-hostile")
        self._behave(path, {"sleep_ms": 300, "prints": "fx-hostile: done 0"})
        return Fixture(path)

    def direct3d9(self):
        path = self._copy("x86", "fx-d3d9")
        self._behave(path, {"sleep_ms": 1000, "window": True})
        return Fixture(path)

    def direct3d12(self):
        """For the real engine only: says which Direct3D it gets, 12 or 11, and ends."""
        return Fixture(self._copy("x64", "fx-d3d12"))

    def hostile(self, arch):
        return Fixture(self._copy(arch, "fx-hostile"))

    # ---- programs that do not start by themselves ----

    def missing_dll(self, arch="x64", delayed=False, file_name=None, after=1):
        """Needs fx-absent.dll, which it does not bring: at once, or `delayed`, when it uses it for the first time, so many
        seconds after its window has come. With the DLL it says that it is there, and ends."""
        name = "fx-delay-dll" if delayed else "fx-missing-dll"
        path = self._copy(arch, name, file_name)
        self._behave(path, {
            "needs": [{"dll": ABSENT, "delayed": delayed}], "window": delayed, "sleep_ms": after * 1000,
            "prints": f"{name}: {FOUND[name]}",
        })
        return Fixture(path, str(after * 1000) if delayed else "")

    def absent_dll(self, arch="x64", file_name=None):
        """What `missing_dll` needs. As the engine has none of that name, it shows whether an added file is used."""
        self._count += 1
        path = self._folder / str(self._count) / (file_name or ABSENT)
        path.parent.mkdir(parents=True)
        shutil.copyfile(self._built / arch / ABSENT, path)
        return path

    def debug_runtime(self):
        """A developer's build, which needs what only comes with Visual Studio."""
        path = self._copy("x64", "fx-debug-crt")
        self._behave(path, {"needs": [{"dll": "msvcp140d.dll"}], "prints": "fx-debug-crt: the DLL is there"})
        return Fixture(path)

    def crash_on(self, *graphics):
        """A game that crashes at its start with these graphics, `all` being every kind, and shows a window with others."""
        path = self._copy("x64", "fx-crash-on")
        self._behave(path, {**_hello(None), "crash_on": _values(graphics)})
        return Fixture(path, " ".join(graphics))

    def empty_on(self, *graphics):
        """For the stand-in only: a game with a large window into which it never draws with these graphics."""
        path = self._copy("x64", "fx-crash-on", "fx-empty-on.exe")
        self._behave(path, {**_hello(None), "empty_on": _values(graphics)})
        return Fixture(path)

    def slow_start(self, seconds):
        """A game that works for so long before it shows its window, as a first start does that prepares everything."""
        path = self._copy("x64", "fx-slow-start")
        ready = {"window_after_ms": int(seconds * 1000), "busy": "cpu", "prints": "fx-slow-start: ready"}
        self._behave(path, {**_hello(None), **ready})
        return Fixture(path, str(int(seconds)))

    def slow_direct3d12(self, works, waits):
        """For the real engine only: a Direct3D 12 game whose window stays empty while it works, and then waits, for so many seconds."""
        return Fixture(self._copy("x64", "fx-slow-d3d12"), f"{works} {waits}")

    def needs_mfc(self, arch="x64", file_name=None):
        """Needs a DLL of Visual C++ for which the engine has no stand-in."""
        path = self._copy(arch, "fx-needs-mfc", file_name)
        self._behave(path, {**_hello(None), "needs": [{"dll": "mfc140u.dll"}]})
        return Fixture(path)

    def visual_c(self, arch="x64", file_name="setup.exe"):
        """Microsoft's installer of Visual C++, as programs bring it along, with a signature that test programs trust. It
        brings that DLL."""
        path = self._copy(arch, "fx-redist", file_name)
        folder = {"x64": "system32", "x86": "syswow64"}[arch]
        self._behave(path, {"writes": [f"C:\\windows\\{folder}\\mfc140u.dll"]})
        name = f"Microsoft Visual C++ 2015-2022 Redistributable ({arch}) - 14.38.33130"
        subprocess.run([self._built.parent / "sign", path, name], check=True, timeout=60)
        return path

    # ---- installers ----

    def setup(self, family=None, **options):
        """An installer of the family, or one that is only named like one. Options:

        name="Fx Hello", version="1.2.3"   what it installs
        exit=0                             exit code
        nothing=True                       installs nothing
        slow=3                             seconds of work before it installs
        hang=True                          never comes to an end and installs nothing
        child=3000                         leaves a process behind that lives so many milliseconds
        handover=True                      ends at once; a copy of it does the work
        launch=True                        starts the installed program at the end ("Launch now")
        auto=500                           has a window and presses its button by itself after so many milliseconds
        driver=True                        tries to install a driver
        closes_after=3                     the installed program closes by itself after so many seconds
        """
        name = f"fx-setup-{family}" if family else "fx-setup"
        path = self._copy("x86", name)
        if not family or "auto" in options or options.get("launch"):
            self.windowed.add(path)
        if self._fake:
            self._behave(path, _fake_setup(**options))
        else:
            path.with_suffix(".args").write_text(_setup_switches(**options), encoding="utf-8")
        return Fixture(path)

    def steam(self):
        """Steam's installer, on the fake engine only: it leaves a program called steam.exe in Steam's folder."""
        path = self._copy("x86", "fx-setup-nsis", "SteamSetup.exe")
        self._behave(path, {"sleep_ms": 200, "writes": [{"path": "G:\\Steam\\steam.exe", "program": _hello(None)}]})
        return Fixture(path)


def _values(graphics):
    """Values of the engine's rule for these kinds, `all` being every one."""
    kinds = {"dxmt": ["default", "dxmt"], "wined3d": ["wined3d"], "mullion": ["mullion"]}
    return [value for kind in (kinds if "all" in graphics else graphics) for value in kinds[kind]]


def _hello(closes_after):
    return {
        "window": True,
        "sleep_ms": FOR_EVER if closes_after is None else int(closes_after * 1000),
        "prints": "fx-hello: window",
    }


def _hello_arguments(closes_after):
    return "" if closes_after is None else f"--close-after {int(closes_after * 1000)}"


def _setup_switches(hang=False, handover=False, closes_after=None, **options):
    words = []
    if hang:
        words += ["--hang", "start"]
    if handover:
        words += ["--handover", "leave"]
    if closes_after is not None:
        words += ["--program-args", f'"{_hello_arguments(closes_after)}"']
    for option, value in options.items():
        words += [f"--{option}"] if value is True else [f"--{option}", f'"{value}"']
    return " ".join(words)


def _fake_setup(
    name="Fx Hello", version="1.2.3", exit=0, nothing=False, slow=0, hang=False, child=0, handover=False, launch=False,
    auto=None, closes_after=None,
):
    folder = f"C:\\Program Files (x86)\\{name}"
    program = f"{folder}\\fx-hello.exe"
    behaviour = {"sleep_ms": FOR_EVER if hang else slow * 1000 + (auto or 200), "exit": exit, "window": auto is not None}
    if not nothing and not hang:
        behaviour["writes"] = [{"path": program, "program": _hello(closes_after)}, f"{folder}\\uninstall.exe"]
        behaviour["shortcut"] = {"path": f"C:\\users\\Public\\Desktop\\{name}.lnk", "target": program}
        behaviour["uninstall"] = {
            "key": name, "name": name, "version": version, "location": folder, "command": f'"{folder}\\uninstall.exe"',
        }
    if handover:
        behaviour = {"sleep_ms": 100, "exit": exit, "spawn": [behaviour]}
    if child:
        behaviour.setdefault("spawn", []).append({"sleep_ms": child})
    if launch:
        behaviour.setdefault("spawn", []).append({"path": program})
    return behaviour
