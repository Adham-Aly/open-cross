"""The library a round starts from: two programs with files that belong to a person, prepared once and then cloned."""
import hashlib
import os
import pathlib
import shutil
import subprocess
import time
import urllib.request

import cleanup
import tomlfile
import victims
from fixtures import FOR_EVER, Fixture, Fixtures
from harness import ROOT

KEEP = "Fx Keep"
MARK = "fx-hello.txt"
"""What every program of ours writes into its Documents when it starts."""
OTHER_SAVED_DATA = "Other Saved Data"
"""In a files folder that has stayed: what programs had saved inside the bottle, and their registry."""
REGISTRY = ("HKCU\\Software\\Fx Damage", "Value")
COMPONENT = "vc2005"
NULL_DRIVER = '\n[Software\\\\Wine\\\\Drivers] 1766620800\n"Graphics"="null"\n'


class QuietFixtures(Fixtures):
    """The same programs without any window, so that hundreds of rounds disturb nobody."""

    @staticmethod
    def _program(**more):
        return {
            "sleep_ms": FOR_EVER,
            # Asks for a component, like an old program.
            "prints": '0024:err:module:import_dll Library MFC80.DLL (which is needed by L"C:\\\\x.exe") not found',
            "spawn": [
                {"at_start": True, "writes": [f"C:\\users\\user\\Documents\\{MARK}"]},
                {"at_start": True, "sleep_ms": FOR_EVER},
            ],
            **more,
        }

    def hello(self):
        path = self._copy("x64", "fx-hello")
        self._behave(path, self._program())
        return Fixture(path)

    def installer(self, name, version, slow):
        """A silent installer that takes so many seconds before it writes anything."""
        if not self._fake:
            return self.setup("nsis", name=name, version=version, slow=max(1, round(slow)))
        path = self._copy("x86", "fx-setup-nsis")
        folder = f"C:\\Program Files (x86)\\{name}"
        program = f"{folder}\\fx-hello.exe"
        files = [f"{folder}\\data\\{number}.txt" for number in range(20)]
        self._behave(path, {
            "sleep_ms": int(slow * 1000),
            "writes": [
                {"path": program, "program": self._program()}, *files, f"{folder}\\uninstall.exe", f"{folder}\\version {version}.txt",
            ],
            "shortcut": {"path": f"C:\\users\\Public\\Desktop\\{name}.lnk", "target": program},
            "uninstall": {
                "key": name, "name": name, "version": version, "location": folder, "command": f'"{folder}\\uninstall.exe"',
            },
        })
        return Fixture(path)

    def portable(self, folder, name):
        """A folder with a program in it."""
        place = folder / name
        (place / "data/levels").mkdir(parents=True)
        for number in range(20):
            (place / f"data/levels/{number}.txt").write_text(f"level {number}" * 200)
        shutil.move(self.hello().path, place / "fx-hello.exe")
        return Fixture(place)


# ---- a person's files ----


def _write(random, folder, names):
    for name in names:
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(random.randbytes(random.choice((0, 1, 700, 70_000))))


class Belongings:
    """What a person has in one bottle, byte for byte."""

    def __init__(self, t, program):
        self.program = program
        self.files_folder = t.files / "Files" / t.bottle(program)["files_folder"]
        self.files, self.inside, self.since_update = {}, {}, {}

    def write(self, t, random):
        names = ("letter.txt", ".hidden", "Économie 総計 🎮.dat", "deep/er/and deeper/x")
        _write(random, self.files_folder / "Documents", names)
        _write(random, self.files_folder / "Saved Games", ("slot 1.sav", "locked/slot 2.sav"))
        _write(random, self.files_folder / "Downloads", ("read only.bin",))
        (self.files_folder / "Documents/a link").symlink_to("letter.txt")
        (self.files_folder / "Downloads/read only.bin").chmod(0o444)
        (self.files_folder / "Saved Games/locked").chmod(0o555)
        self.files = contents(self.files_folder)
        _write(random, t.tree(self.program) / "drive_c", (
            "users/user/AppData/Roaming/Fx/save.dat", "users/user/AppData/Local/Fx/ü.db", "Fx Data/own.ini",
        ))
        self.inside = self._inside(t.tree(self.program))

    def write_since_update(self, t, random):
        _write(random, t.tree(self.program) / "drive_c", ("users/user/AppData/Roaming/Fx/since update.dat",))
        self.since_update = self._inside(t.tree(self.program))

    @staticmethod
    def _inside(tree, drive="drive_c"):
        c = tree / drive
        return {
            f"{folder}/{name}": value
            for folder in ("users/user/AppData/Roaming/Fx", "users/user/AppData/Local/Fx", "Fx Data")
            for name, value in contents(c / folder).items()
        }

    def lost_files(self, folder=None):
        """Differences between the files folder now and as the person left it."""
        now = contents(folder or self.files_folder)
        return differences(self.files, {name: value for name, value in now.items() if name != f"Documents/{MARK}"})

    def lost_inside(self, tree):
        return differences(self.since_update or self.inside, self._inside(tree))

    def lost_when_left(self, folder, only_inside=False):
        """The same after the program has gone and its files have stayed, with what it had saved in its bottle beside them."""
        lost = [] if only_inside else [line for line in self.lost_files(folder) if not line.startswith(f"{OTHER_SAVED_DATA}/")]
        return lost + differences(self.since_update or self.inside, self._inside(folder, OTHER_SAVED_DATA))

    def lost_before_update(self, tree, undoing=False):
        """For a tree from before the update. What was written since then gets there only by an undo."""
        now = self._inside(tree)
        brought = {name for name, value in now.items() if undoing and name not in self.inside and value == self.since_update.get(name)}
        return differences(self.inside, {name: value for name, value in now.items() if name not in brought})


def contents(folder):
    """{name: what is there} of everything in a folder."""
    found = {}
    for path, folders, names in os.walk(folder):
        for name in names + [name for name in folders if os.path.islink(os.path.join(path, name))]:
            file = pathlib.Path(path, name)
            if file.is_symlink():
                value = f"link to {os.readlink(file)}"
            else:
                value = hashlib.sha256(file.read_bytes()).hexdigest()
            found[str(file.relative_to(folder))] = value
    return found


def differences(wanted, now):
    return [
        f"{name}: {'missing' if name not in now else 'new' if name not in wanted else 'changed'}"
        for name in sorted(wanted.keys() | now.keys())
        if wanted.get(name) != now.get(name)
    ]


# ---- the prepared library ----


def component_files():
    """The component's files from Microsoft, fetched once. The app takes only the real ones, so nothing else would do."""
    listed = tomlfile.load(ROOT / "crates/oc-help/data/runtimes.toml")["runtime"]
    kept = ROOT / ".cache/damage"
    for step in next(runtime for runtime in listed if runtime["id"] == COMPONENT)["step"]:
        file = kept / step["sha256"] / step["file_name"]
        if not file.exists():
            with urllib.request.urlopen(step["url"], timeout=60) as answer:
                data = answer.read()
            if hashlib.sha256(data).hexdigest() != step["sha256"]:
                raise ValueError(f"{step['url']} is not the expected file")
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(data)
    return kept


class World:
    """The prepared library, and a fresh copy of it at the same place for every round."""

    def __init__(self, t, random):
        self.t, self.base = t, t.home.with_name(f"{t.home.name}-base")
        self.usual = {}
        """Seconds that operations take when nothing happens."""
        t.set_up()
        if t.fake:
            archive = t.support / "archive"
            archive.mkdir(exist_ok=True)
            for folder in component_files().iterdir():
                shutil.copytree(folder, archive / folder.name)
        else:
            self._make_quiet()
        self.keep = t.install(t.fixtures.installer(KEEP, "1.0", 0.1))
        self.other = t.install(t.fixtures.hello())
        self.belongings = {p["bottle"]: Belongings(t, p) for p in (self.keep, self.other)}
        # Nobody saves in the second in which an installer ends. The app counts that as the installer's.
        time.sleep(1.1)
        for belongings in self.belongings.values():
            belongings.write(t, random)
        key, name = REGISTRY
        t.ocx("run", self.keep["id"], "--", "reg", "add", key, "/v", name, "/d", "kept", "/f", limit=t.patience)
        # The second install gives a tree to go back to.
        t.ocx("install", t.fixtures.installer(KEEP, "2.0", 0.1).path, "--bottle", self.keep["bottle"], "--wait", limit=t.patience)
        time.sleep(1.1)
        self.belongings[self.keep["bottle"]].write_since_update(t, random)
        self.keep, self.other = t.program(self.keep["id"]), t.program(self.other["id"])
        self.open_and_stop(self.keep)
        t.nothing_runs()
        t.home.rename(self.base)

    def _make_quiet(self):
        """Wine's own way to show nothing on the Mac, for every bottle made from this round's template."""
        for file in self.t.support.glob("engines/*/template/user.reg"):
            with open(file, "a", encoding="utf-8") as registry:
                registry.write(NULL_DRIVER)

    def fresh(self):
        """Puts the library back as it was prepared. Paths in it stay true, because the place is the same."""
        self.clear()
        subprocess.run(["/bin/cp", "-cRp", self.base, self.t.home], check=True, timeout=300)

    def clear(self):
        """Stops and deletes what the round left. Returns what was still running."""
        return cleanup.clean(self.t.home)

    # ---- using a program ----

    def open(self, program, from_finder=False):
        """Opens a program and waits until it has written into its files, which proves that it can run."""
        t = self.t
        mark = t.files / "Files" / t.bottle(program)["files_folder"] / "Documents" / MARK
        mark.unlink(missing_ok=True)
        if from_finder:
            t.open_from_finder(t.program(program["id"]))
        else:
            t.ocx("open", program["id"], limit=120)
        t.wait_for(f"{program['name']} to write {mark.name}", mark.exists, 90)

    def open_and_stop(self, program, from_finder=False):
        self.open(program, from_finder)
        self.t.ocx("stop", program["id"], limit=90)
        self.t.equal(processes_of_bottle(self.t, program["bottle"]), [], f"processes after stopping {program['name']}")

    def open_bystander(self):
        """Opens the other program and returns its processes: nothing may happen to them."""
        self.open(self.other)
        seen, last = set(), None
        while seen != last:  # the program that wrote the file ends, and services may still be starting
            last = seen
            time.sleep(1)
            seen = {v.pid for v in victims.alive(self.t.home)}
        return seen


def processes_of_bottle(t, bottle):
    """As the app itself sees them."""
    return [p for p in t.ocx("doctor")["processes"] if p["bottle"] == bottle]


def registry_value(tree):
    """Is the value the person has set still there?"""
    text = (tree / "user.reg").read_text(encoding="utf-8", errors="replace")
    key, name = REGISTRY
    section = key.split("\\", 1)[1].replace("\\", "\\\\")
    _, found, rest = text.partition(f"[{section}]")
    return found and f'"{name}"="kept"' in rest.split("\n[", 1)[0]

