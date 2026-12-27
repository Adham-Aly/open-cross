"""A copy of saves is brought back, and whatever kills the app in between leaves all of the present saves or all of the copy. What
gave way is set aside, and the tree before the last install gets the copy as well."""
import pathlib
import random
import time

OPENS_WINDOWS = True
ROUNDS = 12
MANY = 150
INSIDE = "drive_c/users/user/AppData/Roaming/Fx"
KEY = "HKCU\\Software\\Fx Saves"


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.setup("nsis"))
    # Nobody saves in the second in which an installer ends. The app counts that as the installer's.
    time.sleep(1.1)
    save(t, program, "level 1")
    folder = t.mac / "My Copies"
    folder.mkdir()
    copy = t.ocx("save-copy", program["id"], folder, limit=t.patience)
    t.install(t.fixtures.setup("inno", name="Fx Second"), "--bottle", program["bottle"])
    time.sleep(1.1)
    save(t, program, "level 7")
    letter = files(t, program) / "Documents/letter.txt"
    letter.write_text("today")

    began = time.monotonic()
    back = t.ocx("bring-saves-back", program["id"], copy, limit=t.patience)
    usual = time.monotonic() - began
    t.equal(whole(t, program), "level 1", "the saves after that")
    t.equal(set_aside(t, back["set_aside"]), {"level 7"}, "what gave way")
    before = t.support / "bottles" / program["bottle"] / "trees" / str(t.bottle(program)["previous_tree"]) / INSIDE
    t.equal({path.read_text() for path in before.iterdir()}, {"level 1"}, "saves in the tree before the last install")
    print(f"bringing the copy back took {usual:.1f} s")

    done = 0
    for number in range(ROUNDS):
        save(t, program, "level 7")
        call = t.start("bring-saves-back", program["id"], copy)
        time.sleep(random.uniform(0, usual * 1.1))
        call.process.kill()
        call.process.wait()
        t.ocx("list", limit=t.patience)
        now = whole(t, program)
        t.equal(letter.read_text(), "today", "the letter")
        done += now == "level 1"
    print(f"{ROUNDS} kills: {done} times the copy was there afterwards, {ROUNDS - done} times the saves from before")
    t.ocx("bring-saves-back", program["id"], copy, limit=t.patience)
    t.equal(whole(t, program), "level 1", "the saves in the end")
    t.open(program)
    t.ocx("stop", program["id"])

    t.ocx("undo", program["id"], limit=t.patience)
    t.equal(whole(t, program), "level 1", "the saves after an undo")


def files(t, program):
    return t.files / "Files" / t.bottle(program)["files_folder"]


def places(t, program):
    return [t.tree(program) / INSIDE, files(t, program) / "Saved Games/Fx", files(t, program) / "Documents/Fx"]


def save(t, program, level):
    for place in places(t, program):
        place.mkdir(parents=True, exist_ok=True)
        for number in range(MANY):
            (place / f"{number}.sav").write_text(level)
    t.ocx("run", program["id"], "--", "reg", "add", KEY, "/v", "level", "/d", level, "/f", limit=t.patience)


def whole(t, program):
    """The level of all saves. Nothing is left of what was begun."""
    found = {path.read_text() for place in places(t, program) for path in place.glob("*.sav")}
    answer = str(t.ocx("run", program["id"], "--", "reg", "query", KEY, "/v", "level", limit=t.patience))
    found |= {level for level in ("level 1", "level 7") if level in answer} or {"no key"}
    t.equal(len(found), 1, f"levels in {sorted(found)}")
    bottle = t.bottle(program)
    t.equal(t.trees(program), sorted({bottle["live_tree"], bottle.get("previous_tree")} - {None}), "trees")
    left = [path.name for path in (t.files / "Files").iterdir() if path.name.startswith(".")]
    t.equal(left, [], "files folders that are left")
    t.check(not (t.support / "bottles" / program["bottle"] / "bringing.toml").exists(), "it is still being brought back")
    return found.pop()


def set_aside(t, folder):
    return {path.read_text() for path in pathlib.Path(folder).rglob("*.sav")}
