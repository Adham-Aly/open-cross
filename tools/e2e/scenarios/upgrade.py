"""The library of the first released version in the hands of a later one: nothing is lost, everything works, and a killed first start does no harm."""
import os
import re
import shutil
import time
import uuid

import earlier
from _library import REGISTRY, Copy, Library
from _probes import run

OPENS_WINDOWS = True
NEEDS_VERSION = "v0.1.0"
LIMIT = 3600

KILLS = 8
# What the first start of a new version may change: our own programs and logs, what is made anew from other files, and what an
# interrupted install and a crash had left. Everything else belongs to the person.
MAY_CHANGE = re.compile(r"support/(bin/|logs/|jobs/|work/|app\.lock|bottles/[^/]+/(rules\.txt|lock|launchers/))|launchers/")

# What a killed process leaves of a file of ours that it was just writing. Nothing reads it, and a later start removes it.
UNFINISHED = re.compile(
    r"support/(problems/|bottles/[^/]+/((sessions|receipts|icons)/)?)?\.[^/]+\.[0-9a-f]{32}\.tmp$"
)


def scenario(t):
    old, new = earlier.versions(t.bin_dir)
    t.use_version(old)
    t.set_up()
    library = Library(t)
    moved = t.mac / "On the Desktop.app"
    shutil.copytree(library.programs["portable"]["launcher_path"], moved, symlinks=True)
    die_while_installing(t, library.programs["adjusted"])
    copy = Copy(t)

    killed_first_starts(t, new, library, copy)

    copy.put_back()
    t.use_version(new)
    first_start(t, library, copy)
    old_launchers(t, library, moved)
    changes(t, library)

    copy.put_back()
    while_programs_run(t, old, new, library)
    while_the_old_one_works(t, old, new, library)


def die_while_installing(t, program):
    """Leaves a job behind, with a tree that is not finished."""
    call = t.start("install", t.fixtures.setup("nsis", hang=True).path, "--bottle", program["bottle"], "--wait")
    t.wait_until_installing()
    call.kill()
    t.equal(len(t.jobs()), 1, "unfinished jobs")
    t.equal(len(t.trees(program)), 2, "trees while installing")


def untouched(t, copy):
    """Nothing of the person's was changed by a start, finished or not. Returns the files it had not finished."""
    changed = copy.changes()
    unfinished = [name for name, what in changed.items() if what == "new" and UNFINISHED.match(name)]
    wrong = {name: what for name, what in changed.items() if not MAY_CHANGE.match(name) and name not in unfinished}
    trees = {f"support/bottles/{job['bottle']}/trees/{job['to_tree']}/" for job in copy.jobs}
    wrong = [f"{what}: {name}" for name, what in wrong.items() if not any(name.startswith(tree) for tree in trees)]
    t.equal(wrong, [], "files that the start changed")
    return [t.home / name for name in unfinished]


def grow_old(t, unfinished):
    """As if they had been there for an hour. The kill seldom hits the moment that leaves one, so one is added."""
    bottle = next((t.support / "bottles").glob("*/bottle.toml")).parent
    added = bottle / f".rules.txt.{uuid.uuid4().hex}.tmp"
    added.write_text("half a file")
    for file in (*unfinished, added):
        os.utime(file, times=(time.time() - 3600,) * 2)
    return [*unfinished, added]


def killed_first_starts(t, new, library, copy):
    """Killed at any moment, it leaves a library that opens as if nothing had happened."""
    t.use_version(new)
    copy.put_back()
    began = time.monotonic()
    t.ocx("list", limit=t.patience)
    usual = time.monotonic() - began
    for number in range(KILLS):
        copy.put_back()
        call = t.start("list")
        time.sleep(usual * number / KILLS)
        call.kill()
        unfinished = grow_old(t, untouched(t, copy))
        library.check_views()
        library.check_files()
        library.check_launchers()
        t.equal([file for file in unfinished if file.exists()], [], "unfinished files after the next start")
        t.nothing_left_of_jobs()


def first_start(t, library, copy):
    library.check_views()
    library.check_files()
    library.check_launchers()
    t.equal(untouched(t, copy), [], "unfinished files")
    t.nothing_left_of_jobs()
    t.equal(t.trees(library.programs["adjusted"]), [1], "trees after the interrupted install")


def old_launchers(t, library, moved):
    """Those in our folder were made anew where that is needed, and one that lies somewhere else still opens its program."""
    portable = library.programs["portable"]
    for launcher in (portable["launcher_path"], moved):
        count = len(t.sessions(portable))
        t.open_from_finder({"launcher_path": launcher})
        t.wait_for(f"{launcher} to open its program", lambda: len(t.sessions(portable)) > count)
        t.ocx("wait", portable["id"], "--until", "window")
        t.ocx("stop", portable["id"])


def changes(t, library):
    """What a person does next."""
    p = library.programs
    for name in ("updated", "portable", "copy", "adjusted"):
        said = t.ocx("run", p[name]["id"], "--", "reg", "query", REGISTRY, "/v", "Kept", limit=t.patience)
        t.check(name in said, f"the registry of {p[name]['name']} says {said}")

    t.open(p["adjusted"], "--file", t.mac / "Read Me/note.txt")
    t.check(t.was_given(p["adjusted"], r"M:\note.txt"), "the shared folder has lost its letter")
    t.ocx("stop", p["adjusted"]["id"])

    # A new install into an old bottle, and back.
    trees = t.trees(p["adjusted"])
    new = t.install(t.fixtures.setup("nsis", name="Fx New"), "--bottle", p["adjusted"]["bottle"])
    t.open(new)
    t.ocx("stop", new["id"])
    t.ocx("undo", p["adjusted"]["id"])
    t.equal(t.trees(p["adjusted"]), trees, "trees after going back")
    library.check_files()

    t.ocx("fix", p["fixed"]["id"], "--undo")
    t.equal((t.entry(p["fixed"])["fixes"], t.entry(p["fixed"])["settings"]["graphics"]), ([], "automatic"), "after Undo All")

    # Back to before an update that the earlier version has made, and to before what it has added.
    t.ocx("undo", p["updated"]["id"])
    t.equal(t.program(p["updated"]["id"])["name"], "Fx Writer", "name after going back")
    t.equal(t.trees(p["updated"]), [1], "trees after going back")
    since = t.mac_path(p["updated"], library.SINCE_UPDATE)
    t.equal(since.read_text(), "new", "what was saved since the update")
    t.open(p["updated"])
    t.ocx("stop", p["updated"]["id"])

    added = lambda: [path.read_text() for path in t.mac_path(p["portable"], r"C:\Programs").rglob("sky.pak")]
    t.equal((len(t.ocx("additions", p["portable"]["id"])), added()), (1, ["blue"]), "additions")
    t.ocx("undo", p["portable"]["id"])
    t.equal((t.ocx("additions", p["portable"]["id"]), added()), ([], []), "additions after going back")

    t.ocx("duplicate", p["closed"]["id"], limit=t.patience)
    t.ocx("set", p["hidden"]["id"], "shown=true")
    t.equal(t.program(p["hidden"]["id"])["shown"], True, "a hidden program that is shown again")

    # Deleted: nothing of it stays.
    letter = t.files / "Files" / t.bottle(p["copy"])["files_folder"] / "Documents/Brief – é.txt"
    t.ocx("remove", p["copy"]["id"])
    t.check(not t.bottle_folder(p["copy"]).exists(), "the bottle is still there")
    t.check(not letter.parents[1].exists(), "its files are still there")

    t.ocx("remove", p["renamed"]["id"])
    t.check(not t.bottle_folder(p["renamed"]).exists(), "the bottle of two programs is still there")
    if not t.fake:
        for name in ("seven_zip", "notepad"):
            t.open(p[name])
            t.ocx("stop", p[name]["id"])
        run(t, p["component"]).has(t, "fx-missing-dll: the DLL is there")


def while_programs_run(t, old, new, library):
    """The app is replaced while programs run that it has started."""
    p = library.programs
    t.use_version(old)
    t.ocx("list", limit=t.patience)
    t.open(p["adjusted"])
    t.open_from_finder(p["portable"])
    t.ocx("wait", p["portable"]["id"], "--until", "window")
    t.use_version(new)

    running = t.engine_processes()
    for name in ("adjusted", "portable"):
        t.equal(t.program(p[name]["id"])["state"], "running", f"state of {p[name]['name']}")
    t.equal(t.engine_processes().keys(), running.keys(), "processes after the start of the new version")
    library.check_launchers()
    library.check_files()

    # Another program of the bottle joins the session that the earlier version has started.
    t.ocx("open", p["adjusted"]["id"], "--file", t.mac / "Read Me/note.txt")
    t.wait_for("a second session", lambda: len(t.sessions(p["adjusted"])) == 2)
    t.equal(t.sessions(p["adjusted"])[-1]["owns_session"], False, "who owns the session")
    t.ocx("stop", p["adjusted"]["id"])
    for session in t.sessions(p["adjusted"]):
        t.equal(session["outcome"], "stopped", "outcome")
    t.equal(t.program(p["portable"]["id"])["state"], "running", "the other program")
    t.ocx("stop", p["portable"]["id"])
    t.equal(t.engine_processes(), {}, "engine processes after Stop")
    for name in ("adjusted", "portable"):
        t.equal(t.program(p[name]["id"])["problem"], None, f"problem of {p[name]['name']}")
        t.open(p[name])
        t.ocx("stop", p[name]["id"])


def while_the_old_one_works(t, old, new, library):
    """The app is replaced while the old one is still open: the new one leaves everything to it."""
    t.use_version(old)
    call = t.start("install", t.fixtures.setup("nsis", hang=True).path, "--wait")
    t.wait_until_installing()
    t.use_version(new)
    t.ocx_fails("already-running", "list")
    t.check(t.engine_processes(), "the installer was stopped")
    call.cancel()
    call.fail("cancelled", t.patience)
    t.nothing_left_of_jobs()
    library.check_files()
