"""For scenarios on the real engine: the probe programs of tools/e2e/probe/features, and what a program and the engine wrote."""
import contextlib
import os
import pathlib
import re
import shutil
import struct
import subprocess

from fixtures import Fixture
from harness import ROOT, Call

SOURCES = ROOT / "tools/e2e/probe/features"

CPU = {"x86": "x86", "x64": "amd64"}
MANIFEST = '''<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">{}</assembly>'''
DEPENDENCY = '''<dependency><dependentAssembly><assemblyIdentity type="win32" name="{}" version="{}"
processorArchitecture="{arch}" publicKeyToken="1fc8b3b9a1e18e3b"/></dependentAssembly></dependency>'''


class Probes:
    def __init__(self, t):
        self._t, self._built, self._count = t, t.home / "probes", 0
        subprocess.run([SOURCES / "build.sh", self._built], check=True, stdout=subprocess.DEVNULL, timeout=300)

    def file(self, name, *arguments):
        """A probe with a folder of its own."""
        self._count += 1
        source = self._built / f"{name}.exe"
        path = self._t.home / "downloads" / f"probe-{self._count}" / source.name
        path.parent.mkdir(parents=True)
        shutil.copyfile(source, path)
        _without_console(path)
        return Fixture(path, " ".join(arguments))

    def needing(self, arch, dll, assembly=None):
        """A program that Windows starts only with this DLL. It prints "the DLL is there" then.

        `assembly`: name and version of the side-by-side assembly the DLL is in, as Visual C++ 2005 and 2008 have it.
        """
        self._count += 1
        path = self._t.home / "downloads" / f"needs-{self._count}" / f"needs-{dll.partition('.')[0]}-{arch}.exe"
        path.parent.mkdir(parents=True)
        target = {"x86": "i686", "x64": "x86_64"}[arch]
        tools = pathlib.Path(os.environ["OC_LLVM_MINGW"]) / "bin"
        work = self._built / path.parent.name
        work.mkdir()
        (work / "it.def").write_text(f"LIBRARY {dll}\nEXPORTS\nabsent\n")
        (work / "it.manifest").write_text(MANIFEST.format(assembly and DEPENDENCY.format(*assembly, arch=CPU[arch]) or ""))
        (work / "it.rc").write_text('1 24 "it.manifest"\n')
        undecorated = ["-k"] if arch == "x86" else []
        for command in (
            [tools / f"{target}-w64-mingw32-dlltool", *undecorated, "-d", "it.def", "-l", "it.a"],
            [tools / f"{target}-w64-mingw32-windres", "it.rc", "it.o"],
            [tools / f"{target}-w64-mingw32-clang", "-municode", "-mwindows", "-O1", "-DUNICODE", "-D_UNICODE",
             "-o", path, ROOT / "win/fixtures/fx-missing-dll.c", "it.o", "it.a"],
        ):
            subprocess.run(command, check=True, cwd=work, timeout=120)
        return Fixture(path)

    def install(self, name, *arguments, windows=False):
        """Adds a probe to the library. Unless `windows` is set, none of its windows can appear on the Mac."""
        program = self._t.install(self.file(name, *arguments))
        return program if windows else without_windows(self._t, program)


@contextlib.contextmanager
def microsofts_files(t):
    """What Microsoft offers for download is fetched once and then kept for the next run. OpenCross checks every file itself."""
    kept, archive = ROOT / ".cache/components", t.support / "archive"
    kept.mkdir(parents=True, exist_ok=True)
    subprocess.run(["/bin/cp", "-cRp", f"{kept}/", archive], check=True)
    yield
    for folder in archive.iterdir():
        if folder.is_dir() and not (kept / folder.name).exists():
            subprocess.run(["/bin/cp", "-cRp", folder, kept], check=True)


def _without_console(path):
    """A console program gets a console window, and what it prints goes there. As a normal program it writes to the log."""
    data = bytearray(path.read_bytes())
    header = struct.unpack_from("<I", data, 0x3C)[0]
    struct.pack_into("<H", data, header + 24 + 68, 2)  # IMAGE_SUBSYSTEM_WINDOWS_GUI
    path.write_bytes(data)


def without_windows(t, program):
    """Wine's empty graphics driver for everything in this program's bottle."""
    t.ocx("run", program["id"], "--", "reg", "add", r"HKCU\Software\Wine\Drivers", "/v", "Graphics", "/d", "null", "/f")
    t.ocx("stop", program["id"])  # the driver is chosen when a session starts
    return program


def change(t, program, *changes):
    t.ocx("set", program["id"], *changes)


def run(t, program):
    """Opens a program that ends by itself, and returns its log."""
    # Not through t.ocx: that asks for the screen, which programs without windows do not need.
    # One that lacks a file fails, and its session has the log all the same.
    Call(t, [t.home / "bin/ocx", "--background", "open", program["id"]]).finish(t.patience)
    session = t.wait_ended(program)
    return Log(pathlib.Path(session["log"]).read_text(errors="replace"), session)


class Log:
    def __init__(self, text, session):
        self.text, self.outcome = text, session["outcome"]

    def choices(self, exe):
        """What the engine chose for this program: {"d3d9": "mtld3d", "env NAME": "value", ...}."""
        block = re.search(rf"^compatdb: {re.escape(exe)} \[.*\n((?:compatdb:   .*\n?)*)", self.text, re.M | re.I)
        found = {}
        for line in block[1].splitlines() if block else []:
            line = line.removeprefix("compatdb:   ")
            if line.startswith("env "):
                name, _, value = line.removeprefix("env ").partition("=")
                found[f"env {name}"] = value.partition(", ")[0]  # the last one counts
            elif " = " in line:
                name, _, value = line.partition(" = ")
                found[name] = re.split(r"[ ,]", value)[0]
            else:
                found[line.partition(", ")[0]] = ""
        return found

    def has(self, t, words):
        t.check(words in self.text, f"{words!r} is not in the log of the program:\n{self.own_lines()}")

    def has_not(self, t, words):
        t.check(words not in self.text, f"{words!r} is in the log of the program:\n{self.own_lines()}")

    def own_lines(self):
        return "\n".join(line for line in self.text.splitlines() if not line.startswith("compatdb:"))[-3000:]
