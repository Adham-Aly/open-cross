"""Files of OpenCross that somebody deleted, damaged or locked, and what the next start makes of it."""
import os
import shutil
import subprocess

import checks
import victims
from world import processes_of_bottle

CASES = {}
DAMAGE = {
    "emptied": lambda text: b"",
    "cut in half": lambda text: text[: len(text) // 2],
    "overwritten": lambda text: bytes(range(256)) * 4,
    "from a newer version": lambda text: text.replace(b"schema = 1", b"schema = 2", 1) + b"\n[new]\nthing = 1\n",
}


def case(name):
    def keep(function):
        CASES[name] = function
        return function

    return keep


# ---- what always has to hold ----


def all_is_well(world, use=True, files_lost=()):
    """As if nothing had ever happened. `files_lost`: bottles whose files folder was the thing deleted."""
    t = world.t
    checks.age_leftovers(t)
    library = checks.in_order(t)
    t.equal(sorted(library), sorted(world.belongings), "bottles")
    for bottle, belongings in world.belongings.items():
        if bottle not in files_lost:
            t.equal(belongings.lost_files(), [], f"files folder of {belongings.program['name']}")
        live = t.support / "bottles" / bottle / "trees" / str(library[bottle]["live_tree"])
        t.equal(belongings.lost_inside(live), [], f"files inside {belongings.program['name']}")
    if use:
        for program in t.programs():
            world.open_and_stop(program)
    t.nothing_runs()
    checks.second_start_changes_nothing(t)


def install_works(world):
    t = world.t
    done = t.ocx("install", t.fixtures.installer("Fx New", "1.0", 0.1).path, "--wait", limit=t.patience)
    new = t.program(done["added"][0])
    world.open_and_stop(new)
    t.ocx("remove", new["id"])


# ---- deleted ----


def deleted(name, path, works_before_a_start=False, files_lost=False):
    """`path`: which file or folder, from the scenario and the folder of the first program's bottle."""

    @case(f"deleted: {name}")
    def run(world, say):
        t, bottle = world.t, world.t.bottle_folder(world.keep)
        gone = path(t, bottle)
        shutil.rmtree(gone, onerror=_unlock) if gone.is_dir() else gone.unlink()
        if works_before_a_start:
            world.open(world.keep, from_finder=True)
            t.ocx("stop", world.keep["id"], limit=90)
        t.ocx("list")
        all_is_well(world, files_lost=set(world.belongings) if files_lost else ())
        install_works(world)


def _unlock(remove, path, _):
    """For folders of a person without write permission."""
    os.chmod(os.path.dirname(path), 0o755)
    os.chmod(path, 0o755)
    shutil.rmtree(path) if os.path.isdir(path) else os.unlink(path)


deleted("a launcher", lambda t, bottle: t.launchers / "Fx Keep.app")
deleted("the launchers folder", lambda t, bottle: t.launchers)
deleted("a files folder", lambda t, bottle: t.files / "Files" / "Fx Hello", works_before_a_start=True, files_lost=True)
deleted("all files folders", lambda t, bottle: t.files, files_lost=True)
deleted("icons", lambda t, bottle: bottle / "icons", works_before_a_start=True)
deleted("rules.txt", lambda t, bottle: bottle / "rules.txt", works_before_a_start=True)
deleted("the lock", lambda t, bottle: bottle / "lock", works_before_a_start=True)
deleted("sessions", lambda t, bottle: bottle / "sessions", works_before_a_start=True)
deleted("requests", lambda t, bottle: bottle / "requests", works_before_a_start=True)
deleted("settings.toml", lambda t, bottle: t.support / "settings.toml")
deleted("our own programs", lambda t, bottle: t.support / "bin")
deleted("logs", lambda t, bottle: t.support / "logs", works_before_a_start=True)
deleted("downloads", lambda t, bottle: t.support / "archive")
deleted("jobs", lambda t, bottle: t.support / "jobs")


@case("deleted: rules.txt, then opened from Finder")
def without_rules(world, say):
    t = world.t
    (t.bottle_folder(world.keep) / "rules.txt").unlink()
    t.open_from_finder(world.keep)
    # The helper writes them again.
    t.wait_for("the program to be open", lambda: any(not s.get("ended") for s in t.sessions(world.keep)), 60)
    t.check((t.bottle_folder(world.keep) / "rules.txt").exists(), "there are still no rules")
    t.ocx("stop", world.keep["id"], limit=90)
    all_is_well(world)


def engine_part_deleted(name, pattern, repairs_itself=False):
    @case(f"deleted: {name}")
    def run(world, say):
        t = world.t
        for path in list(t.support.glob(pattern)):
            shutil.rmtree(path) if path.is_dir() else path.unlink()
        library = t.ocx("list")
        t.equal(library["engine"]["state"], "missing", "state of the engine")
        t.equal(len(library["programs"]), 2, "programs in the library")
        if repairs_itself:
            install_works(world)
            all_is_well(world)
            return
        t.start("install", t.fixtures.installer("Fx New", "1.0", 0.1).path, "--wait").fail("engine-missing", t.patience)
        code, said = t.start("open", world.keep["id"]).finish(120)
        t.check(code == 0 or said["code"].startswith("engine-"), f"opening says {said}")
        say(f"opening {'says ' + said['code'] if code else 'works'}")
        t.ocx("stop", world.keep["id"], limit=90)
        t.ocx("setup", limit=600)
        all_is_well(world)
        install_works(world)


engine_part_deleted("the engine", "engines")
engine_part_deleted("the engine's programs", "engines/*/wine")
engine_part_deleted("the template", "engines/*/template", repairs_itself=True)
engine_part_deleted("the mark of a ready engine", "engines/*/ready")


@case("deleted: the engine, then a program removed")
def removed_without_engine(world, say):
    t = world.t
    shutil.rmtree(t.support / "engines")
    t.ocx("remove", world.keep["id"])
    library = checks.in_order(t)
    t.equal(sorted(library), [world.other["bottle"]], "bottles")
    checks.belongings_kept(t, world, library)


@case("deleted: the engine, then everything removed")
def everything_removed_without_engine(world, say):
    t = world.t
    shutil.rmtree(t.support / "engines")
    t.ocx("remove-everything", limit=t.patience)
    checks.everything_removed(t, world, files_too=False)


@case("too deep: a save, then everything removed")
def save_nobody_can_open(world, say):
    """Its path is longer than any may be, so its copy fails and nothing goes. When it is gone, or the files go as well,
    everything does."""
    t = world.t
    roaming, deep = t.tree(world.keep) / "drive_c/users/user/AppData/Roaming", "d" * 200
    make = f"cd '{roaming}' && for i in 1 2 3 4 5 6; do mkdir {deep} && cd {deep}; done && echo x > save.dat"
    subprocess.run(["/bin/sh", "-c", make], check=True)
    said = t.ocx_fails("saves-not-copied", "remove-everything", limit=t.patience)
    say(said["params"]["reason"])
    t.check("save.dat" in said["params"]["file"], f"it does not name the file: {said}")
    subprocess.run(["/bin/rm", "-r", roaming / deep], check=True)
    all_is_well(world)
    subprocess.run(["/bin/sh", "-c", make], check=True)
    t.ocx("remove-everything", "--files", limit=t.patience)
    checks.everything_removed(t, world, files_too=True)


@case("moved: the engine, while a program runs")
def engine_moved(world, say):
    t = world.t
    world.open(world.keep)
    (t.support / "engines").rename(t.mac / "Trash")
    code, said = t.start("stop", world.keep["id"]).finish(90)
    left = checks.strangers(t, set())
    say(f"stopping {'says ' + said['code'] if code else 'works'}, {len(left)} processes left")
    t.check(code != 0 or not left, f"it said that everything had stopped, but these run: {left}")
    (t.mac / "Trash").rename(t.support / "engines")
    t.ocx("list")
    t.ocx("stop", world.keep["id"], limit=90)
    all_is_well(world)


@case("deleted: the live tree")
def without_live_tree(world, say):
    t = world.t
    shutil.rmtree(t.tree(world.keep))
    t.ocx("list")
    t.start("open", world.keep["id"]).fail("not-found", 120)
    t.ocx("list")
    belongings = world.belongings[world.keep["bottle"]]
    previous = t.bottle_folder(world.keep) / "trees/1"
    t.equal(belongings.lost_before_update(previous), [], "files in the previous tree")
    # The way back that is left.
    t.ocx("undo", world.keep["id"])
    world.open_and_stop(world.keep)
    t.equal(belongings.lost_files(), [], "files folder")
    world.open_and_stop(world.other)
    t.ocx("remove", world.keep["id"])
    checks.in_order(t)


@case("deleted: the previous tree")
def without_previous_tree(world, say):
    t = world.t
    shutil.rmtree(t.bottle_folder(world.keep) / "trees/1")
    t.ocx("list")
    t.check(not t.program(world.keep["id"])["can_undo_install"], "the library still offers to undo, which cannot work")
    all_is_well(world)


@case("deleted: a whole bottle")
def without_bottle(world, say):
    t = world.t
    shutil.rmtree(t.bottle_folder(world.keep))
    t.ocx("list")
    folder = world.belongings[world.keep["bottle"]].files_folder
    checks.in_order(t, [folder.name])
    checks.belongings_kept(t, world, checks.bottles(t))
    world.open_and_stop(world.other)
    install_works(world)


# ---- damaged ----


@case("bottle.toml overwritten, then everything removed")
def damaged_bottle_removed(world, say):
    """Nobody knows its files folder any more, so what was saved inside gets one of its own."""
    t, belongings = world.t, world.belongings[world.keep["bottle"]]
    damage(t.bottle_folder(world.keep) / "bottle.toml", "overwritten")
    t.ocx("remove-everything", limit=t.patience)
    other = world.belongings[world.other["bottle"]]
    t.equal(checks.names(t.files / "Files"), sorted((belongings.files_folder.name, other.files_folder.name, "Recovered")), "files folders")
    t.equal(belongings.lost_files(), [], "its files folder")
    t.equal(belongings.lost_when_left(t.files / "Files/Recovered", only_inside=True), [], "what it had saved inside")
    t.equal(other.lost_when_left(other.files_folder), [], "files of the other program")


def damage(path, how):
    path.write_bytes(DAMAGE[how](path.read_bytes()))


def damaged_settings(how):
    @case(f"settings.toml {how}")
    def run(world, say):
        t = world.t
        damage(t.support / "settings.toml", how)
        t.ocx("list")
        all_is_well(world)
        install_works(world)


def damaged_bottle(how):
    @case(f"bottle.toml {how}")
    def run(world, say):
        t, folder = world.t, world.t.bottle_folder(world.keep)
        file, belongings = folder / "bottle.toml", world.belongings[world.keep["bottle"]]
        good = file.read_bytes()
        damage(file, how)
        bad = file.read_bytes()
        before = checks.picture(t)
        own = (folder, belongings.files_folder, t.launchers / "Fx Keep.app")

        def untouched(what):
            now = checks.picture(t)
            changed = [
                name for name in before.keys() | now.keys()
                if before.get(name) != now.get(name) and any(top in (t.home / name, *(t.home / name).parents) for top in own)
            ]
            t.equal(sorted(changed)[:10], [], f"changed in the damaged bottle by {what}")

        t.equal([p["id"] for p in t.programs()], [world.other["id"]], "programs in the library")
        untouched("a start")
        t.open_from_finder(world.keep)
        problem = t.wait_for("the helper to say why it does not open", lambda: t.problems(world.keep), 60)[0]
        say(f"the helper says {problem['code']}")
        world.open_and_stop(world.other)
        # The same program once more must not get the files of the one that cannot be read.
        done = t.ocx("install", t.fixtures.installer("Fx Keep", "1.0", 0.1).path, "--wait", limit=t.patience)
        new = t.program(done["added"][0])
        t.check(t.bottle(new)["files_folder"] != belongings.files_folder.name, "a new bottle took the damaged one's files folder")
        t.ocx("remove", new["id"])
        untouched("an install and a removal")
        t.equal(file.read_bytes(), bad, "the damaged file")
        for problem in (t.support / "problems").iterdir():
            problem.unlink()
        file.write_bytes(good)
        t.ocx("list")
        all_is_well(world)


def damaged_job(how, state):
    @case(f"job file {how} while {state}")
    def run(world, say):
        t = world.t
        before = checks.bottles(t)
        call = t.start("install", t.fixtures.installer("Fx New", "1.0", 0.3).path, "--bottle", world.keep["bottle"], "--wait")
        while state not in victims.state_of_jobs(t) and call.process.poll() is None:
            pass
        call.kill()
        files = list((t.support / "jobs").glob("[!.]*.toml"))
        say(f"{len(files)} job files, state {victims.state_of_jobs(t)}")
        for file in files:
            damage(file, how)
        t.ocx("list", limit=120)
        now = checks.bottles(t)
        for bottle in before:
            if now[bottle] != before[bottle]:
                t.check(bottle == world.keep["bottle"] and now[bottle]["previous_tree"] == before[bottle]["live_tree"], "a strange change")
                say("it was committed")
        library = checks.in_order(t)
        checks.belongings_kept(t, world, library)
        for program in t.programs():
            world.open_and_stop(program)
        checks.second_start_changes_nothing(t)


for _how in DAMAGE:
    damaged_settings(_how)
    damaged_bottle(_how)
    damaged_job(_how, "installing")
damaged_job("cut in half", "copying")
damaged_job("emptied", "committed")


# ---- locked ----


def read_only(name, path, everything=False):
    @case(f"read only: {name}")
    def run(world, say):
        t = world.t
        folder = path(t, t.bottle_folder(world.keep))
        folder.mkdir(exist_ok=True)
        locked = {folder: folder.stat().st_mode & 0o777}
        if everything:
            for inner in folder.rglob("*"):
                if inner.is_dir() and not inner.is_symlink() and not {"trees", "engines"} & {*inner.relative_to(folder).parts[:-1]}:
                    locked[inner] = inner.stat().st_mode & 0o777
        file = t.fixtures.installer("Fx New", "1.0", 0.1).path
        for one in locked:
            one.chmod(0o555)
        try:
            for words in (
                ("list",), ("open", world.keep["id"]), ("stop", world.keep["id"]), ("set", world.keep["id"], "language=fr_CA"),
                ("install", file, "--wait"), ("undo", world.keep["id"]),
            ):
                code, said = t.start(*words).finish(t.patience + 60)
                say(f"{words[0]} {said['code'] + ' (' + said['detail'][:90] + ')' if code else 'works'}")
        finally:
            for one, mode in locked.items():
                if one.exists():
                    one.chmod(mode)
        t.ocx("list")
        t.equal(processes_of_bottle(t, world.keep["bottle"]), [], "processes")
        checks.age_leftovers(t)
        # What worked meanwhile is allowed to have worked.
        library = checks.in_order(t)
        checks.belongings_kept(t, world, library, undoing=True)
        for program in t.programs():
            world.open_and_stop(program)
        checks.second_start_changes_nothing(t)
        install_works(world)


read_only("the support folder", lambda t, bottle: t.support)
read_only("the support folder with everything in it", lambda t, bottle: t.support, everything=True)
read_only("the bottles folder", lambda t, bottle: t.support / "bottles")
read_only("a bottle", lambda t, bottle: bottle)
read_only("the trees of a bottle", lambda t, bottle: bottle / "trees")
read_only("the jobs folder", lambda t, bottle: t.support / "jobs")
read_only("the work folder", lambda t, bottle: t.support / "work")
read_only("the launchers folder", lambda t, bottle: t.launchers)
read_only("the files folder", lambda t, bottle: t.files / "Files")
read_only("the logs", lambda t, bottle: t.support / "logs")
