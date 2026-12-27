"""What every game goes through once somebody has played it: a newer copy, back again, deleted, added again. Its saves survive
the first two, and so do large files that somebody has put beside it. After Delete they come back from a copy, and only then."""
import hashlib
import os
import pathlib
import time

import _real as real

LARGE = 130 << 20
NAMED, UNNAMED = "saves/by hand.sav", "world.dat"


def round_trip(t, program, newer, again, saved, go_on, flags=()):
    """`newer`, `again`: what is put over it, and what it is added from after Delete. `saved(program)`: the files that the game
    itself has saved. `go_on(program)` plays on from them. `flags`: for `install`. The program is
    gone afterwards."""
    own = own_folder(t, program)
    for name in (NAMED, UNNAMED):
        path = own / name
        path.parent.mkdir(exist_ok=True)
        with open(path, "wb") as file:
            for _ in range(LARGE >> 20):
                file.write(os.urandom(1 << 20))
    before = state(t, program, saved)
    t.check(before["game"], "the game has saved nothing")
    old = digest(exe(t, program))

    began = time.monotonic()
    t.ocx("add", program["id"], newer, limit=600)
    t.nothing_left_of_jobs()
    program = t.program(program["id"])
    real.say(f"newer copy over it in {time.monotonic() - began:.0f} s")
    t.equal(state(t, program, saved), before, "saves after a newer copy")
    new = digest(exe(t, program))
    t.check(new != old, "the newer copy was not put in")

    t.ocx("undo", program["id"], limit=t.patience)
    t.equal(digest(exe(t, program)), old, "the program after Undo")
    t.equal(state(t, program, saved), before, "saves after Undo")

    offer = t.ocx("before-remove", program["id"], limit=t.patience)
    parts = offer["saves_bytes"] + offer["program_bytes"] + (offer["documents"] or {"bytes": 0})["bytes"]
    t.equal(offer["total_bytes"], parts, "all sizes before Delete")
    t.check(offer["saves_bytes"] >= LARGE and offer["copy_bytes"] >= 2 * LARGE, f"sizes before Delete: {offer}")
    real.say("saves: " + ", ".join(f"{p['kind']} {p['title']} ({p['bytes']})" for p in offer["saves"]))
    copy = t.ocx("save-copy", program["id"], t.mac, limit=600)
    t.ocx("remove", program["id"], limit=t.patience)
    t.equal(t.programs(), [], "programs after Delete")
    t.check(not t.bottle_folder(program).exists(), "its bottle is still there")
    t.check(not pathlib.Path(program["files_path"]).exists(), "its files are still there")

    done = t.ocx("install", again, *flags, "--wait", limit=600)
    program = t.program(done["added"][0])
    real.no_links(t, program)
    t.equal(state(t, program, saved), {"game": {}, NAMED: None, UNNAMED: None}, "saves of a program that was deleted")
    t.equal(t.ocx("saves-copy", copy)["programs"], [program["id"]], "programs that the copy fits")
    t.ocx("bring-saves-back", program["id"], copy, limit=600)
    t.equal(state(t, program, saved), before, "saves after the copy was brought back")
    go_on(program)
    t.ocx("remove", program["id"], limit=t.patience)
    t.check(pathlib.Path(copy).exists(), "the copy went with the program")


def state(t, program, saved):
    own = own_folder(t, program)
    large = {name: digest(own / name) if (own / name).exists() else None for name in (NAMED, UNNAMED)}
    return {"game": saved(program), **large}


def exe(t, program):
    return t.mac_path(program, t.entry(program)["target"]["path"])


def own_folder(t, program):
    return exe(t, program).parent


def digest(path):
    read = hashlib.sha256()
    with open(path, "rb") as file:
        for part in iter(lambda: file.read(1 << 20), b""):
            read.update(part)
    return read.hexdigest()


def digests(folder, pattern="*"):
    """By the path below `folder`."""
    return {str(path.relative_to(folder)): digest(path) for path in sorted(folder.rglob(pattern)) if path.is_file()}
