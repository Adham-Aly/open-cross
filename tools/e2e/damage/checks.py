"""What has to be true of a folder of OpenCross after any accident and the next start."""
import os
import pathlib
import re
import subprocess
import time

import cleanup
import tomlfile
import victims
from world import MARK, OTHER_SAVED_DATA, registry_value

OWN_FILES = {
    "settings.toml", "settings.damaged.toml", "app.lock", "bin", "archive", "engines", "bottles", "jobs", "work", "logs", "problems",
}
OWN_PROGRAMS = {"opencross-helper", "opencross-launcher", "oc-runner.exe", "version"}
_TEMPORARY = re.compile(r"\..+\.[0-9a-f]{32}\.tmp")


def bottles(t):
    """{ID: bottle.toml}. Every folder of a bottle has to have a readable one."""
    found = {}
    for folder in (t.support / "bottles" / name for name in names(t.support / "bottles")):
        file = folder / "bottle.toml"
        t.check(file.is_file(), f"{folder.name} is a bottle without bottle.toml: {sorted(os.listdir(folder))}")
        found[folder.name] = tomlfile.load(file)
    return found


def age_leftovers(t):
    """The next start may be a day later: what killed writers left is old by then."""
    long_ago = time.time() - 86_400
    for path in t.support.rglob(".*.tmp"):
        if "drive_c" not in path.parts and _TEMPORARY.fullmatch(path.name):
            os.utime(path, (long_ago, long_ago))


def in_order(t, kept_files=()):
    """Everything on the disk belongs to a program in the library, and nothing is missing. `kept_files`: names of files
    folders that belong to nobody any more and are the person's."""
    library = bottles(t)
    listed = {p["id"]: p for p in t.ocx("list")["programs"]}
    entries = {p["id"]: p for bottle in library.values() for p in bottle["program"]}
    t.equal(sorted(listed), sorted(entries), "programs in the library")
    for bottle in library.values():
        _bottle_in_order(t, bottle)
    _launchers_in_order(t, library)

    t.equal(sorted(set(names(t.support)) - OWN_FILES), [], "unknown files in the support folder")
    t.equal(names(t.support / "jobs"), [], "files of jobs")
    t.equal(names(t.support / "work"), [], "work folder")
    t.equal(sorted(set(names(t.support / "bin")) ^ OWN_PROGRAMS), [], "our own programs")
    logs = {name for name in names(t.support / "logs") if re.fullmatch(r"[0-9a-f-]{36}", name)}
    t.equal(sorted(logs - set(entries)), [], "logs of programs that are gone")
    folders = {bottle["files_folder"] for bottle in library.values()} | set(kept_files)
    t.equal(sorted(set(names(t.files / "Files")) - folders), [], "files folders of nobody")
    old = [str(p.relative_to(t.home)) for p in t.support.rglob(".*") if p.name.endswith((".tmp", ".new")) and "drive_c" not in p.parts]
    t.equal(old, [], "temporary files of killed writers")
    for log in (t.support / "logs").glob("*.log"):
        t.check("panicked at" not in log.read_text(errors="replace"), f"{log.name} tells of a panic")
    return library


def _bottle_in_order(t, bottle):
    folder, name = t.support / "bottles" / bottle["id"], bottle["name"]
    live, previous = bottle["live_tree"], bottle.get("previous_tree")
    trees = sorted(str(tree) for tree in (live, previous) if tree is not None)
    t.equal(names(folder / "trees"), trees, f"trees of {name}")
    for tree in trees:
        for part in ("drive_c/windows", "dosdevices", "system.reg", "user.reg"):
            t.check((folder / "trees" / tree / part).exists(), f"tree {tree} of {name} has no {part}")
        t.check(not (folder / "trees" / tree / "dosdevices/d:").is_symlink(), f"tree {tree} of {name} still has the installer's drive")
    t.check((folder / "rules.txt").is_file(), f"{name} has no rules.txt")
    for program in bottle["program"]:
        if program["target"]["type"] == "windows":
            file = t.mac_path({"bottle": bottle["id"]}, program["target"]["path"])
            t.check(file.is_file(), f"{program['name']} has no program file: {file}")
        receipt = folder / "receipts" / f"{program['id']}.toml"
        t.check(receipt.is_file(), f"{program['name']} has no receipt")
        t.check(tomlfile.load(receipt)["tree"] <= live, f"the receipt of {program['name']} tells of an install that is not there")
    known = {p["id"] for p in bottle["program"]}
    for part in ("receipts", "icons"):
        found = {file.split(".")[0] for file in names(folder / part)}
        t.equal(sorted(found - known), [], f"{part} of {name} that belong to nobody")


def _launchers_in_order(t, library):
    """Exactly one Mac app for each program: in the launchers folder, or in its bottle when it is not shown."""
    wanted = {}
    for bottle in library.values():
        for program in bottle["program"]:
            folder = t.launchers if program["shown"] else t.support / "bottles" / bottle["id"] / "launchers"
            wanted.setdefault(folder, {})[program["id"]] = program
    places = {t.launchers, *wanted, *(t.support / "bottles" / bottle / "launchers" for bottle in library)}
    for folder in places:
        found = {}
        for name in names(folder):
            content = tomlfile.load(folder / name / "Contents/Resources/launcher.toml")
            t.check(content["program"] not in found, f"two launchers for one program: {name} and {found.get(content['program'])}")
            found[content["program"]] = name
            subprocess.run(["/usr/bin/codesign", "--verify", "--strict", folder / name], check=True, capture_output=True)
        t.equal(sorted(found), sorted(wanted.get(folder, {})), f"launchers in {folder.relative_to(t.home)}")
        for program, name in found.items():
            title = wanted[folder][program]["name"]
            t.check(re.fullmatch(re.escape(title) + r"( \d+)?\.app", name), f"the launcher of {title} is called {name}")


def names(folder):
    return sorted(name for name in os.listdir(folder) if name != ".DS_Store") if folder.exists() else []


# ---- a person's files ----


def belongings_kept(t, world, library, undoing=False):
    """The files of every bottle that is still there. `undoing`: an undo has begun, and may have been stopped at any moment."""
    for bottle, belongings in world.belongings.items():
        name = belongings.program["name"]
        if bottle not in library:
            continue
        t.equal(belongings.lost_files(), [], f"files folder of {name}")
        trees = t.support / "bottles" / bottle / "trees"
        live = trees / str(library[bottle]["live_tree"])
        previous = library[bottle].get("previous_tree")
        # Also after an undo: it takes along what was written since the update.
        t.equal(belongings.lost_inside(live), [], f"files inside {name}")
        if previous:
            tree = trees / str(previous)
            lost = belongings.lost_before_update(tree, undoing) if previous == 1 else belongings.lost_inside(tree)
            t.equal(lost, [], f"files in the previous tree of {name}")
        if bottle == world.keep["bottle"]:
            t.check(registry_value(live), f"the registry of {name} lost a value")


# ---- what was deleted ----

# Lines about every program are in these two. They know it by its ID only.
OUR_LOGS = ("support/logs/app.log", "support/logs/helper.log")


def session_folders(t, bottle="*"):
    """Where the engine's servers of these trees keep something, outside of our own folders."""
    return [cleanup.server_folder(tree) for tree in (t.support / "bottles").glob(f"{bottle}/trees/*")]


def nothing_left_of(t, bottle, sessions):
    """`bottle`: its bottle.toml from before. `sessions`: its `session_folders`."""
    ids = [bottle["id"], *(program["id"] for program in bottle["program"])]
    found = [str(folder) for folder in sessions if folder.exists()]
    for top in (t.support, t.files, t.launchers):
        for path, folders, files in os.walk(top):
            folders[:] = [name for name in folders if pathlib.Path(path, name) != t.support / "engines"]
            for file in (pathlib.Path(path, name) for name in folders + files):
                name = str(file.relative_to(t.home))
                if any(id in file.name for id in ids) or name not in OUR_LOGS and _names(file, ids):
                    found.append(name)
    t.equal(found, [], f"left of {bottle['name']}")


def _names(file, ids):
    """Does it say one of them? Files of ours that do are small."""
    if file.is_symlink() or not file.is_file() or file.stat().st_size > 1 << 20:
        return False
    text = file.read_bytes()
    return any(id.encode() in text for id in ids)


def everything_removed(t, world, files_too):
    """The library is a new one. Of the old one nothing is left but the files of the person, when those were to stay."""
    kept = {} if files_too else {belongings.files_folder: belongings for belongings in world.belongings.values()}
    in_order(t, [folder.name for folder in kept])
    t.equal(names(t.support / "bottles") + names(t.support / "engines") + names(t.launchers), [], "bottles, engines and Mac apps")
    t.equal(names(t.files / "Files"), sorted(folder.name for folder in kept), "files folders")
    # The start that came since has made the folder for Steam's games.
    others = [str(path) for path in t.files.rglob("*") if path.is_file() and t.files / "Files" not in path.parents]
    t.equal(others, [], "what else is in the folder for files")
    for folder, belongings in kept.items():
        t.equal(belongings.lost_when_left(folder), [], f"files of {belongings.program['name']}")
    for folder in kept.keys() & {world.belongings[world.keep["bottle"]].files_folder}:
        t.check(registry_value(folder / OTHER_SAVED_DATA), "the registry of the program is lost")


# ---- nothing changes ----


def picture(t, but=()):
    """Every file and folder with its age and place on the disk. Leaves out logs, folders in `but`, and what programs of
    ours write themselves, maybe at this moment."""
    found = {}
    for top in (t.support, t.files, t.launchers):
        for path, folders, files in os.walk(top):
            here = pathlib.Path(path)
            folders[:] = [name for name in folders if here / name not in but and here / name != t.support / "logs"]
            for name in folders + [name for name in files if name != MARK]:
                file = here / name
                info = os.lstat(file)
                is_folder = name in folders and not file.is_symlink()
                about = (info.st_ino, info.st_mode) + (() if is_folder else (info.st_size, info.st_mtime_ns))
                found[str(file.relative_to(t.home))] = about
    return found


def second_start_changes_nothing(t, running_bottles=()):
    but = {t.support / "bottles" / bottle for bottle in running_bottles}
    before, library = picture(t, but), t.ocx("list")
    after = picture(t, but)
    changed = sorted(name for name in before.keys() | after.keys() if before.get(name) != after.get(name))
    t.equal(changed[:20], [], "changed by a start with nothing to do")
    again = t.ocx("list")
    t.equal(again["programs"], library["programs"], "library after another start")
    t.equal(again["jobs"], [], "jobs after another start")


def running_bottles(listed):
    """Bottles with an open program, by what the library says."""
    return {program["bottle"] for program in listed["programs"] if program["state"] != "idle"}


def strangers(t, spared, expected=()):
    """Processes that should not be there. Those that are just ending get a moment."""
    left = {}

    def gone():
        left.clear()
        left.update({v.pid: v.role for v in victims.alive(t.home, spared) if v.role not in expected})
        return not left

    end = time.monotonic() + 10
    while not gone() and time.monotonic() < end:
        time.sleep(0.2)
    return dict(left)
