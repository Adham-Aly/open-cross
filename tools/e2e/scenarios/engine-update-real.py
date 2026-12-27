"""The Mac gets macOS 27, and with it another engine: every program goes on, with its saves and with what the person has chosen.
Then the same folders on a Mac that stayed behind: nothing in them is changed."""
import time

OPENS_WINDOWS = True
ENGINES = ("real",)
OLD, NEW = "mach9-0.4.0", "mach9-0.9.0-rc.1"
VERSION = {name: name.removeprefix("mach9-") for name in (OLD, NEW)}


def scenario(t):
    t.pretend_macos_of(VERSION[OLD])
    t.bring_engine(VERSION[OLD])
    t.ocx("setup", limit=600)
    first = t.install(t.fixtures.hello())
    second = t.install(t.fixtures.slow_start(1))
    t.equal([t.bottle(each)["engine"] for each in (first, second)], [OLD, OLD], "engines on macOS 26")
    t.ocx("set", first["id"], "graphics=compatible")
    t.ocx("add", first["id"], t.fixtures.absent_dll(), limit=t.patience)
    # What is written in the second in which something was added counts as a part of that, and stays there with Undo.
    time.sleep(1.1)
    save = t.tree(first) / "drive_c/save.dat"
    save.write_text("level 3")
    opens(t, first)
    t.equal(identity(t, first).is_symlink(), True, "the first engine's own name for macOS stands behind the program's")

    # macOS is new and there is no internet: the earlier engine still does its work.
    t.pretend_macos_of(VERSION[NEW])
    t.environment["OPENCROSS_OFFLINE"] = "1"
    opens(t, first)
    t.equal(t.bottle(first)["engine"], OLD, "the engine while the new one is missing")

    del t.environment["OPENCROSS_OFFLINE"]
    t.bring_engine(VERSION[NEW])
    # Opened in Finder while OpenCross is closed. The others move when OpenCross starts.
    t.open_from_finder(first)
    t.wait_for("its window", lambda: t.sessions(first)[-1]["window_seen"] and t.sessions(first)[-1]["outcome"] == "running", t.patience)
    t.equal([t.bottle(each)["engine"] for each in (first, second)], [NEW, OLD], "engines after that")
    t.ocx("stop", first["id"], limit=t.patience)
    t.equal(t.bottle(second)["engine"], NEW, "the engine of the other program")
    left = [folder.name for folder in (t.support / "engines").iterdir()]
    t.equal(left, [NEW], "engines that are left")
    for program in (first, second):
        opens(t, program)
    t.equal((len(t.trees(first)), len(t.trees(second))), (2, 1), "trees")
    t.equal((t.tree(first) / "drive_c/save.dat").read_text(), "level 3", "the save")
    t.equal(t.entry(first)["settings"]["graphics"], "compatible", "what the person has chosen")
    t.equal(needs_answer(t, first), [], "questions of Wine")
    for program in (first, second):
        names = [path.name for path in identity(t, program).parent.iterdir()]
        t.equal("Info.plist" in names, False, "its name after the update")

    # What can be taken back was made with the earlier engine.
    t.ocx("undo", first["id"], limit=t.patience)
    opens(t, first)
    t.equal((t.tree(first) / "drive_c/save.dat").read_text(), "level 3", "the save after Undo")
    t.equal(needs_answer(t, first), [], "questions of Wine after Undo")

    t.pretend_macos_of(VERSION[OLD])
    before = t.bottle(first)
    t.equal(t.program(first["id"])["problem"]["code"], "from-newer", "what is said on the other Mac")
    t.ocx_fails("from-newer", "open", first["id"])
    t.ocx_fails("from-newer", "set", first["id"], "graphics=automatic")
    t.equal(t.bottle(first), before, "bottle.toml")


def opens(t, program):
    t.open(program)
    t.equal(t.sessions(program)[-1]["outcome"], "running", "outcome")
    t.ocx("stop", program["id"])
    t.nothing_runs()


def identity(t, program):
    """Only for an engine whose own file bears the name of another app."""
    return t.support / "bottles" / program["bottle"] / "faces" / program["id"] / "Contents/Info.plist"


def needs_answer(t, program):
    """Wine asks for its Mono or Gecko when a tree still leads to the other engine."""
    return [line for line in t.logs(program).splitlines() if "install_wine_mono" in line or "mscoree" in line and "err:" in line]
