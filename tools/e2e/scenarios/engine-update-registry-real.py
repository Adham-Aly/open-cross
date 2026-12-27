"""A program saves its settings in the registry when it closes, and the bottle moves to the newer engine in the next moment, while
the engine's server still holds what was written. Ten times, because it is a matter of moments."""
import re

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 1800
OLD, NEW = "0.4.0", "0.9.0-rc.1"
ROUNDS = 10


def scenario(t):
    t.pretend_macos_of(OLD)
    t.bring_engine(OLD)
    t.ocx("setup", limit=600)
    t.bring_engine(NEW)
    # When the server has gone and written everything, a move at any moment has the value. So a loss below is no error of this test.
    t.equal(moves(t, "word-0", at_once=False), ("word-0", False), "a move after the server's end")
    lost, in_time = [], 0
    for number in range(1, ROUNDS + 1):
        found, was_there = moves(t, f"word-{number}")
        in_time += was_there
        if found != f"word-{number}":
            lost.append(f"round {number}: {found!r}")
    print(f"the server was still there in {in_time} of {ROUNDS} rounds; the value was lost in {len(lost)}")
    t.check(in_time, "the server had gone each time, so this shows nothing")
    t.equal(lost, [], "values that are not in the new tree")


def moves(t, word, at_once=True):
    """Returns what the new tree holds, and whether the server was still there when the move was about to begin."""
    t.pretend_macos_of(OLD)
    # The last round's move was the last use of it.
    if not (t.support / "engines" / f"mach9-{OLD}" / "ready").exists():
        t.bring_engine(OLD)
    program = t.install(t.fixtures.last_word(3, word))
    t.equal(t.bottle(program)["engine"], f"mach9-{OLD}", "the engine before")
    t.nothing_runs()
    t.open(program)
    t.wait_for("its end", lambda: t.sessions(program)[-1].get("ended"), 60)
    t.check(f"fx-last-word: wrote {word}" in t.logs(program), f"it has not written: {t.logs(program)[-500:]}")
    if not at_once:
        t.nothing_runs()
    was_there = bool(t.engine_processes())
    # As in the app: once nothing is open any more, the bottle moves.
    t.pretend_macos_of(NEW)
    t.ocx("list", limit=t.patience)
    t.wait_for("the move", lambda: moved(t, program), t.patience)
    registry = (t.tree(program) / "user.reg").read_text(errors="replace")
    t.ocx("remove", program["id"], limit=t.patience)
    found = re.search(r'^\[Software\\\\Fx Last Word\].*?^"word"="(.*?)"$', registry, re.MULTILINE | re.DOTALL)
    return found and found[1], was_there


def moved(t, program):
    if t.bottle(program)["engine"] == f"mach9-{NEW}":
        return True
    # What did not work at this moment is tried again when the app starts.
    t.ocx("list", limit=t.patience)
    return False
