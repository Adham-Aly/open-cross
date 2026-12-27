"""A folder with forty programs is one question as well: all of them are in it, the right one is suggested, and each can be picked."""
import _games

OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    maker = _games.Maker(t.mac, t.home / "compiler", t.fake)
    tool = _games.Exe("Tool", icon=_games.GREY)
    names = [f"tool {number:02}.exe" for number in range(1, 40)]
    folder = maker.game("Big Toolbox", {
        "Big Toolbox.exe": _games.Exe("Big Toolbox", icon=_games.RED),
        **{f"{'more/' * (number % 3)}{name}": tool for number, name in enumerate(names)},
    })
    rows = t.asked(folder)
    t.equal(sorted(row["name"] for row in rows), sorted(["Big Toolbox.exe", *names]), "the programs in the question")
    t.equal([row["name"] for row in rows if row["is_best"]], ["Big Toolbox.exe"], "the one that is suggested")
    t.equal(rows[0]["name"], "Big Toolbox.exe", "the first row")
    known = len(t.programs())
    # Not the suggested one, and one that lies deeper.
    job = t.ocx("install", folder, "--choose", "tool 39.exe", "--wait", limit=t.patience)
    # Some of the others are listed with it as well, without cards of their own.
    program = t.program(job["added"][0])
    target = t.mac_path(program, t.entry(program)["target"]["path"])
    t.equal(target.name, "tool 39.exe", "the main program")
    there = next(path for path in target.parents if path.parent.name == "Programs")
    t.equal(len(list(there.rglob("*.exe"))), 40, "programs in the copy")
    t.equal(len(t.programs()), known + 1, "cards")
    t.nothing_left_of_jobs()
