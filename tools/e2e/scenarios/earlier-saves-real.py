"""The Mac gets another engine, and the person wants the saves from before that: they come back, the present ones stay as a copy,
and whatever kills the app in between leaves all of one or all of the other."""
import random
import time

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 1800
OLD, NEW = "0.4.0", "0.9.0-rc.1"
ROUNDS = 15
KEYS = ("HKCU\\Software\\Fx Saves", "HKCU\\Software\\Microsoft\\Microsoft Games\\Fx")
INSIDE = "drive_c/users/user/AppData/Roaming/Fx/save.dat"
IN_FILES = ("Saved Games/slot.sav", "Documents/My Games/Fx/profile")
LETTER = "Documents/letter.txt"


def scenario(t):
    t.pretend_macos_of(OLD)
    t.bring_engine(OLD)
    t.ocx("setup", limit=600)
    program = t.install(t.fixtures.hello())
    never_saved = t.install(t.fixtures.slow_start(1))
    save(t, program, "level 1")
    t.bring_engine(NEW)
    t.pretend_macos_of(NEW)
    t.ocx("list", limit=t.patience)
    for each in (program, never_saved):
        t.wait_for("the move", lambda: t.bottle(each)["engine"] == f"mach9-{NEW}", t.patience)
    t.equal(kinds(t, program), ["before-macos-update"], "copies after the move")
    t.equal(kinds(t, never_saved), [], "copies of a program that has saved nothing")
    t.equal(saved(t, program), ["level 1"], "the saves after the move")
    save(t, program, "level 7")
    letter(t, program).write_text("today")

    # It is open: that is ended first.
    t.open(program)
    first = copies(t, program)[0]["id"]
    began = time.monotonic()
    t.ocx("bring-earlier-saves-back", program["id"], first, limit=t.patience)
    usual = time.monotonic() - began
    t.equal(whole(t, program), "level 1", "the saves after that")
    t.equal(kinds(t, program), ["before-bringing-back", "before-macos-update"], "copies after that")
    opens(t, program)
    print(f"bringing back took {usual:.1f} s, with the end of the program")

    began = time.monotonic()
    t.ocx("bring-earlier-saves-back", program["id"], copies(t, program)[0]["id"], limit=t.patience)
    usual = time.monotonic() - began
    t.equal(whole(t, program), "level 7", "the later saves")
    print(f"{usual:.1f} s when nothing runs")

    done = 0
    for number in range(ROUNDS):
        before = whole(t, program)
        wanted = "level 1" if before == "level 7" else "level 7"
        newest, oldest = copies(t, program)
        call = t.start("bring-earlier-saves-back", program["id"], (oldest if wanted == "level 1" else newest)["id"])
        time.sleep(random.uniform(0, usual * 1.1))
        call.process.kill()
        call.process.wait()
        if number % 3 == 0:
            # Opened in Finder, while OpenCross is closed.
            t.open_from_finder(program)
            t.wait_for("its window", lambda: t.sessions(program)[-1]["window_seen"] and t.sessions(program)[-1]["outcome"] == "running", t.patience)
            t.ocx("stop", program["id"])
        t.ocx("list", limit=t.patience)
        now = whole(t, program)
        t.check(now in (before, wanted), f"round {number}: {now}")
        t.equal(len(copies(t, program)), 2, f"copies after round {number}")
        done += now == wanted
    print(f"{ROUNDS} kills: {done} times the others were there afterwards, {ROUNDS - done} times those from before")
    opens(t, program)
    later_program(t, program)

    t.ocx("remove", program["id"], limit=t.patience)
    t.check(not (t.support / "bottles" / program["bottle"]).exists(), "something is left of the program")


def later_program(t, program):
    """One that was installed after the move keeps what it has saved, and still starts."""
    later = t.install(t.fixtures.setup("nsis", name="Fx Later"), "--bottle", program["bottle"])
    # Nobody saves in the second in which an installer ends. The app counts that as the installer's.
    time.sleep(1.1)
    key = "HKCU\\Software\\Later"
    places = [t.tree(later) / "drive_c/users/user/AppData/Roaming/Later/save.dat", files(t, later) / "Saved Games/Later/slot"]
    for place in places:
        place.parent.mkdir(parents=True, exist_ok=True)
        place.write_text("later")
    t.ocx("run", later["id"], "--", "reg", "add", key, "/v", "level", "/d", "later", "/f", limit=t.patience)
    save(t, program, "level 7")
    before_the_move = copies(t, program)[-1]
    t.equal(before_the_move["kind"], "before-macos-update", "the oldest copy")
    t.check(before_the_move["id"] not in [copy["id"] for copy in copies(t, later)], "it is said to be of the later program")
    t.ocx("bring-earlier-saves-back", program["id"], before_the_move["id"], limit=t.patience)
    t.equal(whole(t, program), "level 1", "the saves of the first program")
    places[0] = t.tree(later) / places[0].relative_to(places[0].parents[6])
    t.equal([place.read_text() for place in places], ["later"] * 2, "files of the later one")
    answer = str(t.ocx("run", later["id"], "--", "reg", "query", key, "/v", "level", limit=t.patience))
    t.check("later" in answer.replace("Later", ""), f"the key of the later one: {answer}")
    opens(t, later)
    opens(t, program)


def files(t, program):
    return t.files / "Files" / t.bottle(program)["files_folder"]


def letter(t, program):
    return files(t, program) / LETTER


def save(t, program, level):
    places = [t.tree(program) / INSIDE, *(files(t, program) / name for name in IN_FILES)]
    for place in places:
        place.parent.mkdir(parents=True, exist_ok=True)
        place.write_text(level)
    for key in KEYS:
        t.ocx("run", program["id"], "--", "reg", "add", key, "/v", "level", "/d", level, "/f", limit=t.patience)


def saved(t, program):
    """Every level that is somewhere: one, or something was mixed."""
    places = [t.tree(program) / INSIDE, *(files(t, program) / name for name in IN_FILES)]
    found = {place.read_text() if place.exists() else f"no {place.name}" for place in places}
    # As the engine itself sees it.
    for key in KEYS:
        answer = str(t.ocx("run", program["id"], "--", "reg", "query", key, "/v", "level", limit=t.patience))
        found |= {level for level in ("level 1", "level 7") if level in answer} or {f"no {key}"}
    return sorted(found)


def whole(t, program):
    """The level of all saves. Nothing is left of what was begun, and the letter is as it was."""
    found = saved(t, program)
    t.equal(len(found), 1, f"levels in {found}")
    t.equal(letter(t, program).read_text(), "today", "the letter")
    # The live one, and after an install the one that Undo goes back to.
    trees = {t.bottle(program)["live_tree"], t.bottle(program).get("previous_tree")} - {None}
    t.equal(len(t.trees(program)), len(trees), "trees")
    left = [path.name for path in (t.files / "Files").iterdir() if path.name.startswith(".back-")]
    t.equal(left, [], "files folders that are left")
    t.check(not (t.support / "bottles" / program["bottle"] / "bringing.toml").exists(), "it is still being brought back")
    return found[0]


def copies(t, program):
    return t.program(program["id"])["earlier_saves"]


def kinds(t, program):
    return [copy["kind"] for copy in copies(t, program)]


def opens(t, program):
    t.open(program)
    t.equal(t.sessions(program)[-1]["outcome"], "running", "outcome")
    t.ocx("stop", program["id"])
    t.nothing_runs()
