"""Deleting a program: every place that is ours looks as before it was added, and nothing of anybody else's has changed."""
import os
import pathlib
import subprocess
import time

import _games
import cleanup
from _library import REGISTRY, Copy, files
from fixtures import Fixture

OPENS_WINDOWS = True

# In every file and folder of the program, so that whatever is left of it can be found.
NAME = "Zanzibar Cave"
KILLS = 8
SAVES = {
    r"C:\users\user\AppData\LocalLow\Maker\Game\save.dat": "level 9",
    r"C:\users\user\AppData\Roaming\Game\state.dat": "state",
    r"C:\ProgramData\Maker\Game\profile.dat": "profile",
    r"C:\users\user\Saved Games\slot 1.sav": "slot",
    r"C:\Fx Data\own.ini": "own",
}
LETTER = r"C:\users\user\Documents\letter.txt"
# Lines about every program are in these two. They know it by its ID only.
OUR_LOGS = ("support/logs/app.log", "support/logs/helper.log")


def scenario(t):
    t.set_up()
    others(t)
    folder = download(t)
    # What is made once for all programs, like the list of a new folder, is there before the comparison.
    t.ocx("remove", t.install(folder)["id"], limit=t.patience)
    t.nothing_runs()
    before = places(t)

    program = t.install(folder)
    use(t, program)
    the_warning(t, program)
    copy = a_copy_of_the_saves(t, program)
    known = files(t.mac)
    t.open(program)
    servers = [cleanup.server_folder(tree) for tree in cleanup.trees(t.bottle_folder(program))]
    ids = [each["id"] for each in t.programs() if each["bottle"] == program["bottle"]]
    t.ocx("remove", program["id"], limit=t.patience)

    t.nothing_runs()
    t.equal(files(t.mac), known, "the person's own folders")
    t.equal(difference(before, places(t)), [], "what is not as before the program was added")
    t.equal(naming(t, [NAME, program["bottle"], *ids]), [], "files of ours that still name it")
    said = [name for name in OUR_LOGS if NAME in (t.home / name).read_text(errors="replace")]
    t.equal(said, [], "logs of ours that have its name or a path of it")
    t.equal([str(server) for server in servers if server.exists()], [], "folders of its sessions")
    t.equal([app["name"] for app in t.programs()], ["Fx Keeper"], "programs")

    again = t.install(folder)
    for place in (*SAVES, LETTER):
        t.check(not t.mac_path(again, place).exists(), f"{place} is there again")
    bring_the_copy_back(t, again, copy)
    t.ocx("remove", again["id"], limit=t.patience)

    killed(t, folder)
    if t.fake:
        steam(t)
    t.nothing_left_of_jobs()


def others(t):
    """Somebody else's program, with everything it can have."""
    keeper = t.install(t.fixtures.setup("nsis", name="Fx Keeper"))
    save(t, keeper)
    t.ocx("folder", keeper["id"], "add", shared(t))
    t.open(keeper)
    t.ocx("stop", keeper["id"])


def shared(t):
    folder = t.mac / "Shared"
    folder.mkdir(exist_ok=True)
    (folder / "family.txt").write_text("family")
    return folder


def download(t):
    folder = t.mac / "Downloads" / NAME
    maker = _games.Maker(folder.parent, t.home / "compiler", t.fake)
    maker.game(NAME, {f"{NAME}.exe": _games.Exe(NAME, icon=_games.RED), f"{NAME}.pak": "pictures"})
    return Fixture(folder)


def save(t, program):
    for place, text in (SAVES | {LETTER: "dear"}).items():
        path = t.mac_path(program, place)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    t.ocx("run", program["id"], "--", "reg", "add", REGISTRY, "/v", "Reached", "/d", "level 9", "/f", limit=t.patience)


def use(t, program):
    """Everything a person does with a program: play, share a folder, change settings, add a mod and an installer, go back."""
    t.ocx("folder", program["id"], "add", shared(t), "--write")
    t.ocx("set", program["id"], "graphics=compatible", "language=de_DE")
    t.open(program)
    t.ocx("stop", program["id"])
    mod = t.mac / "Downloads" / f"{NAME} Mod"
    mod.mkdir()
    (mod / f"{NAME} sky.pak").write_text("blue")
    t.ocx("add", program["id"], mod, limit=t.patience)
    extra = t.fixtures.setup("nsis", name=f"{NAME} Extra")
    t.install(extra, "--bottle", program["bottle"])
    t.ocx("undo", program["id"], limit=t.patience)
    t.install(extra, "--bottle", program["bottle"])
    # A job that comes to nothing leaves a log as well.
    t.start("install", t.fixtures.setup("nsis", exit=7, nothing=True).path, "--bottle", program["bottle"], "--wait").fail(None, t.patience)
    t.stays("the installs are over", lambda: t.programs(), 2)
    save(t, program)
    # Links that lead out of what is ours. Whoever follows one deletes the family's file.
    for folder in (t.files / "Files" / t.bottle(program)["files_folder"], t.mac_path(program, r"C:\Programs")):
        (folder / "out").symlink_to(shared(t))


def the_warning(t, program):
    said = t.ocx("before-remove", program["id"], limit=t.patience)
    t.equal(said["name"], NAME, "the name in the warning")
    t.equal(said["programs"], [f"{NAME} Extra"], "what else is said to go")
    t.equal((said["running"], said["games"]), (False, None), "running, and games")
    t.equal((said["documents"]["count"], said["documents"]["bytes"]), (1, 4), "documents")
    t.check(pathlib.Path(said["documents"]["path"], "letter.txt").exists(), f"no letter in {said['documents']['path']}")
    least = sum(map(len, SAVES.values()))
    t.check(said["saves_bytes"] >= least, f"{said['saves_bytes']} bytes of saves, but {least} were saved")
    t.equal(sum(place["bytes"] for place in said["saves"]), said["saves_bytes"], "the places of the saves together")
    parts = said["saves_bytes"] + said["documents"]["bytes"] + said["program_bytes"]
    t.equal(said["total_bytes"], parts, "the parts together")


def a_copy_of_the_saves(t, program):
    chosen = t.mac / "My Copies"
    chosen.mkdir()
    copy = pathlib.Path(t.ocx("save-copy", program["id"], chosen, limit=t.patience))
    t.equal(copy, chosen / f"{NAME} Saves", "the copy")
    inside = {path.name for path in copy.rglob("*") if path.is_file()}
    wanted = {place.rsplit("\\", 1)[-1] for place in (*SAVES, LETTER)}
    t.equal(wanted - inside, set(), "saves that are not in the copy")
    t.check(not list(copy.rglob("*.exe")), "the copy has programs in it")
    return copy


def bring_the_copy_back(t, program, copy):
    found = t.ocx("saves-copy", copy)
    t.equal((found["name"], found["programs"]), (NAME, [program["id"]]), "whose copy it is")
    t.ocx("bring-saves-back", program["id"], copy, limit=t.patience)
    for place, text in (SAVES | {LETTER: "dear"}).items():
        path = t.mac_path(program, place)
        t.equal(path.exists() and path.read_text(), text, f"{place} from the copy")
    said = t.ocx("run", program["id"], "--", "reg", "query", REGISTRY, "/v", "Reached", limit=t.patience)
    t.check("level 9" in said, f"the registry says {said}")


def killed(t, folder):
    """At any moment: the next start finds the whole program, or finishes what was begun."""
    t.nothing_runs()
    before = places(t)
    program = t.install(folder)
    save(t, program)
    t.nothing_runs()
    whole = Copy(t)
    began = time.monotonic()
    t.ocx("remove", program["id"], limit=t.patience)
    usual = time.monotonic() - began
    went = 0
    for number in range(KILLS):
        whole.put_back()
        call = t.start("remove", program["id"])
        time.sleep(usual * number / KILLS)
        call.kill()
        if any(each["id"] == program["id"] for each in t.programs()):
            for place, text in (SAVES | {LETTER: "dear"}).items():
                t.equal(t.mac_path(program, place).read_text(), text, f"{place} of a program that is still there")
            t.ocx("remove", program["id"], limit=t.patience)
        else:
            went += 1
            end = time.monotonic() + 10  # the next start finishes it
            while difference(before, places(t)) and time.monotonic() < end:
                t.pause()
        t.equal(difference(before, places(t)), [], f"what is not as before, killed at {number} of {KILLS}")
    print(f"{went} of {KILLS} were killed after the program had left the library")


def steam(t):
    """Its folder was moved to where the person has other things. The games go with it, and nothing else."""
    disk = t.mac / "Games Disk"
    disk.mkdir()
    (disk / "wedding.mov").write_text("film")
    t.ocx("steam-dir", disk)
    known = files(t.mac)
    t.nothing_runs()
    before = places(t)
    app = t.program(t.ocx("add-steam", "--file", t.fixtures.steam().path)["added"][0])
    games = disk / "Steam/steamapps"
    for number, name in ((70, "Half"), (80, "Third")):
        (games / "common" / name).mkdir(parents=True)
        (games / "common" / name / "data.pak").write_text("x" * 1000)
        (games / f"appmanifest_{number}.acf").write_text(
            f'"AppState"\n{{\n"appid" "{number}"\n"name" "{name}"\n"StateFlags" "4"\n"installdir" "{name}"\n}}\n'
        )
    said = t.ocx("before-remove", app["id"], limit=t.patience)
    t.equal((sorted(said["games"]["names"]), said["games"]["path"]), (["Half", "Third"], str(disk / "Steam")), "the games")
    t.check(said["games"]["bytes"] >= 2000, f"the games have {said['games']['bytes']} bytes")
    t.ocx("remove", app["id"], limit=t.patience)
    t.nothing_runs()
    t.equal(files(t.mac), known, "the folder that the person has chosen")
    t.equal(difference(before, places(t)), [], "what is not as before Steam was added")


# ---- every place ----


def places(t):
    """{name: what it is} of everything in our folders, folders too, and of the engine's caches outside them."""
    found = {name: what for name, what in files(t.home).items() if not name.startswith("mac/") and name not in OUR_LOGS}
    for top in ("support", "files", "launchers"):
        for path, names, _ in os.walk(t.home / top):
            if path == str(t.support / "engines"):
                names.clear()
            found[f"{pathlib.Path(path).relative_to(t.home)}/"] = "folder"
    return found | {f"cache of the engine: {name}": "there" for name in caches() if NAME.lower() in name.lower()}


def caches():
    """Names in the folders that the sandbox opens to every program."""
    top = subprocess.run(["/usr/bin/getconf", "DARWIN_USER_CACHE_DIR"], capture_output=True, text=True, check=True).stdout.strip()
    return [
        os.path.join(path, name) for cache in ("app.mach9", "app.mach9.loader") for path, folders, names in os.walk(top + cache)
        for name in folders + names
    ]


def difference(before, now):
    return [
        f"{'gone' if name not in now else 'new' if name not in before else 'changed'}: {name}"
        for name in sorted(before.keys() | now.keys()) if before.get(name) != now.get(name)
    ]


def naming(t, words):
    words = [word.encode() for word in words] + [NAME.encode("utf-16-le")]
    return [
        name for name in files(t.home) if not name.startswith("mac/") and name not in OUR_LOGS
        and not (path := t.home / name).is_symlink() and any(word in path.read_bytes() for word in words)
    ]
