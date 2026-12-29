"""A library with everything a person can have, and what must not get lost of it."""
import hashlib
import os
import pathlib
import shutil
import subprocess

import _launchers
import cleanup
import tomlfile
from _probes import Probes, microsofts_files, without_windows
from fixtures import Fixture
from harness import ROOT

REGISTRY = r"HKCU\Software\Fx Library"
FOLDERS = ("support", "files", "launchers", "mac")
MANIFEST = '"AppState"\n{\n"appid" "70"\n"name" "Half"\n"StateFlags" "4"\n"installdir" "Half"\n}\n'
# What a program looks like in the library. The rest is measured anew, or is words that may change.
LASTING = (
    "id", "bottle", "name", "icon_path", "state", "is_steam", "steam_app", "shown", "launcher_path", "bottle_name",
    "bottle_programs", "last_opened", "can_undo_install", "files_path", "restart_needed", "settings", "folders",
)


class Library:
    """Makes the library with the programs that are in place now."""

    SINCE_UPDATE = r"C:\users\user\AppData\Local\since the update.txt"

    def __init__(self, t):
        self.t = t
        self.saves = {}
        """{path on the Mac: content} of what a person saved."""
        self.make()
        t.nothing_runs()
        self.programs = {name: t.program(program["id"]) for name, program in self.made.items()}
        self.views = {program["id"]: program for program in t.ocx("list")["programs"]}
        self.storage = t.ocx("storage")
        self.bottles = {file: tomlfile.load(file) for file in (t.support / "bottles").glob("*/bottle.toml")}
        self.launchers = {app: _launchers.identity(app) for app in _launchers.all_of(t)}

    def make(self):
        t = self.t
        made = self.made = {}

        # Installed, updated since, and used before and after that.
        made["updated"] = t.install(t.fixtures.setup("nsis", name="Fx Writer", version="1.0"))
        self.save(made["updated"], "before the update")
        t.install(t.fixtures.setup("nsis", name="Fx Writer", version="2.0"), "--bottle", made["updated"]["bottle"])
        # Within the same second it would be the installer's.
        t.stays("the update is installed", lambda: t.programs(), 2)
        t.mac_path(made["updated"], self.SINCE_UPDATE).write_text("new")

        # Without an installer, with a copy of its own that went another way.
        made["portable"] = t.install(t.fixtures.hello("x86"))
        self.save(made["portable"], "original")
        t.ocx("duplicate", made["portable"]["id"], limit=t.patience)
        known = {program["id"] for program in made.values()}
        made["copy"] = next(program for program in t.programs() if program["id"] not in known)
        self.save(made["copy"], "copy")
        mod = t.mac / "Better Sky"
        mod.mkdir()
        (mod / "sky.pak").write_text("blue")
        t.ocx("add", made["portable"]["id"], mod, limit=t.patience)

        # Every setting is another than the usual one, and two folders are shared.
        made["adjusted"] = program = t.install(t.fixtures.hello())
        # Which one that is depends on the version.
        high_resolution = str(not program["settings"]["high_resolution"]).lower()
        t.ocx("set", program["id"], "graphics=compatible", "maths=exact", "hide_direct3d12=true", "apple_opengl=true",
              "performance_overlay=true", f"high_resolution={high_resolution}", "fast_sync=false", "language=ja_JP",
              'arguments=--close-after 600000', "env=FX_ONE=1 = one", "env=FX_TWO=zwei")
        for name, flags in (("Read Me", ()), ("Écrits 総計", ("--write",))):
            (t.mac / name).mkdir()
            (t.mac / name / "note.txt").write_text(name)
            t.ocx("folder", program["id"], "add", t.mac / name, *flags)
        self.save(program, "adjusted")

        # Two programs in one bottle: one has a new name, the other one is hidden.
        made["renamed"] = program = t.install(t.fixtures.setup("inno", name="Fx Two"))
        made["hidden"] = t.install(t.fixtures.setup("nsis", name="Fx Extra"), "--bottle", program["bottle"])
        t.ocx("set", program["id"], "name=Mein Lieblingsprogramm ½")
        t.ocx("set", made["hidden"]["id"], "shown=false")
        (t.bottle_folder(program) / "links").write_text("always\n")

        # An old game with some steps of Try a Fix.
        made["fixed"] = program = t.install(t.fixtures.direct3d9())
        for _ in range(2):
            t.ocx("fix", program["id"], "--apply", t.ocx("fix", program["id"])["id"])
        # Its Mac app got another name and another place in Finder.
        (t.launchers / "Spiele").mkdir()
        pathlib.Path(program["launcher_path"]).rename(t.launchers / "Spiele/Old Game.app")

        # Closed three times, and crashed.
        made["closed"] = program = t.install(t.fixtures.hello(closes_after=5))
        for _ in range(3):
            t.open(program)
            t.equal(t.wait_ended(program)["outcome"], "ended", "outcome")
        made["crashed"] = program = t.install(t.fixtures.crash())
        t.ocx("open", program["id"])
        t.equal(t.wait_ended(program)["outcome"], "crashed", "outcome")

        for name in ("updated", "portable", "copy", "adjusted"):
            program = made[name]
            t.ocx("run", program["id"], "--", "reg", "add", REGISTRY, "/v", "Kept", "/d", name, "/f", limit=t.patience)

        # Steam's games are on another disk.
        self.steam = t.mac / "Games Disk"
        self.steam.mkdir()
        t.ocx("steam-dir", self.steam)
        self.make_steam() if t.fake else self.make_real_programs()

    def make_steam(self):
        t = self.t
        added = t.ocx("add-steam", "--file", t.fixtures.steam().path)["added"]
        self.made["steam"] = t.program(added[0])
        apps = self.steam / "Steam/steamapps"
        (apps / "common/Half").mkdir(parents=True)
        (apps / "libraryfolders.vdf").write_text('"libraryfolders"\n{\n"0"\n{\n"path" "G:\\\\Steam"\n}\n}\n')
        (apps / "appmanifest_70.acf").write_text(MANIFEST)
        self.made["game"] = next(program for program in t.programs() if program["steam_app"] == 70)

    def make_real_programs(self):
        """What people use, and a component from Microsoft."""
        t, made = self.t, self.made
        made["seven_zip"] = t.install(Fixture(ROOT / "test-programs/7z2606-x64.msi"))
        made["notepad"] = t.install(Fixture(ROOT / "test-programs/npp.8.9.9.1.Installer.x64.exe"))
        for name in ("seven_zip", "notepad"):
            (t.bottle_folder(made[name]) / "links").write_text("never\n")
            self.save(made[name], name)
        # Written by Windows programs, into the folders that lie outside the bottle.
        for folder in ("Documents", "Saved Games"):
            line = rf"cd /d C:\users\user\{folder}&& echo saved> by-cmd.txt"
            t.ocx("run", made["notepad"]["id"], "--", "cmd", "/c", line, limit=t.patience)
            path = pathlib.Path(made["notepad"]["files_path"]) / folder / "by-cmd.txt"
            self.saves[path] = path.read_text()
            t.equal(self.saves[path].strip(), "saved", "what cmd wrote")
        with microsofts_files(t):
            made["component"] = without_windows(t, t.install(Probes(t).needing("x64", "mfc140u.dll")))
        t.equal(t.bottle(made["component"])["runtimes"], {"vc2022": 1}, "components")

    def save(self, program, text):
        for windows in (r"C:\users\user\Documents\Brief – é.txt", r"C:\users\user\Saved Games\slot 1.sav",
                        r"C:\users\user\AppData\Roaming\Fx\state.dat", r"C:\users\user\Videos\film.mp4", r"C:\Fx Data\own.ini"):
            path = self.t.mac_path(program, windows)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
            self.saves[path] = text

    # ---- later ----

    def check_views(self):
        """Every program looks in the library as before."""
        t = self.t
        now = {program["id"]: program for program in t.ocx("list")["programs"]}
        t.equal(now.keys(), self.views.keys(), "programs")
        for wanted, found in ((view, now[id]) for id, view in self.views.items()):
            for field in LASTING:
                t.equal(found[field], wanted[field], f"{field} of {wanted['name']}")
            t.equal(len(found["fixes"]), len(wanted["fixes"]), f"steps tried for {wanted['name']}")
            t.equal(code(found["problem"]), code(wanted["problem"]), f"problem of {wanted['name']}")
        t.equal(t.ocx("storage")["steam_dir"], self.storage["steam_dir"], "Steam's folder")

    def check_files(self):
        """Every setting that was in a file is still in it, and every saved file is as it was."""
        t = self.t
        for file, wanted in self.bottles.items():
            t.equal(lost(wanted, tomlfile.load(file)), [], f"lost from {file}")
        for path, text in self.saves.items():
            t.equal(path.read_text(), text, path)

    def check_launchers(self):
        """Each Mac app lies where the person has put it, under its name, and is one of this version."""
        t = self.t
        t.equal(_launchers.all_of(t), list(self.launchers), "Mac apps")
        for app, identity in self.launchers.items():
            t.check(_launchers.identity(app) == identity, f"the identifier or the icon of {app} is another one")
            _launchers.check(t, app)


def code(problem):
    return problem and problem["code"]


def lost(wanted, now, at=""):
    """What a newer file no longer says. More may be in it."""
    if isinstance(wanted, dict) and isinstance(now, dict):
        return [line for key, value in wanted.items() for line in lost(value, now.get(key), f"{at}.{key}")]
    if isinstance(wanted, list) and isinstance(now, list) and len(wanted) == len(now):
        return [line for number, value in enumerate(wanted) for line in lost(value, now[number], f"{at}[{number}]")]
    return [] if wanted == now else [f"{at}: {wanted!r} is now {now!r}"]


# ---- the whole library ----


class Copy:
    """The library at one moment. Its paths stay true, because it is put back at the same place."""

    def __init__(self, t):
        self._t, self._folder = t, t.home / "copy"
        cleanup.stop(t.home)
        self._folder.mkdir()
        _clone(t.home, self._folder)
        self.files, self.jobs = files(t.home), t.jobs()

    def put_back(self):
        cleanup.stop(self._t.home)
        for folder in (self._t.home / name for name in FOLDERS):
            if folder.exists():
                shutil.rmtree(folder)
        _clone(self._folder, self._t.home)

    def changes(self):
        """{file: what happened to it} since then."""
        now = files(self._t.home)
        return {
            name: "gone" if name not in now else "new" if name not in self.files else "changed"
            for name in sorted(self.files.keys() | now.keys())
            if self.files.get(name) != now.get(name)
        }


def _clone(home, to):
    subprocess.run(["/bin/cp", "-cRp", *(home / name for name in FOLDERS), to], check=True, timeout=300)


def files(home):
    """{name: what it is} of every file and link of the library, except the engine's own."""
    found = {}
    for top in FOLDERS:
        for path, folders, names in os.walk(home / top):
            if path == str(home / "support/engines"):
                folders.clear()
                continue
            for name in names + [name for name in folders if os.path.islink(os.path.join(path, name))]:
                file = pathlib.Path(path, name)
                found[str(file.relative_to(home))] = _content(file)
    return found


def _content(file):
    if file.is_symlink():
        return f"link to {os.readlink(file)}"
    info = file.lstat()
    # The engine's files make up nearly all of a tree. Whoever writes to a file also changes its time.
    if info.st_size > 1 << 20:
        return (info.st_size, info.st_mtime_ns)
    return hashlib.sha256(file.read_bytes()).hexdigest()
