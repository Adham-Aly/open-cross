"""Folders of the Mac: letters, read only or not, added while the program runs, unplugged, removed."""
import shutil

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.hello())
    music, work = t.mac / "Music", t.mac / "My Work"
    for folder in (music, work):
        folder.mkdir()
        (folder / "note.txt").write_text(folder.name)

    t.ocx_fails("not-found", "folder", program["id"], "add", t.mac / "missing")
    for forbidden in ("/", "/Users", t.home, t.support, t.support / "bottles", t.launchers):
        t.start("folder", program["id"], "add", forbidden).fail(None)
    t.equal(t.bottle(program).get("folder", []), [], "folders")

    t.ocx("folder", program["id"], "add", music)
    t.ocx("folder", program["id"], "add", work, "--write")
    expected = [("M", str(music), False), ("N", str(work), True)]
    t.equal(shared(t, program), expected, "folders")

    t.open(program, "--file", music / "note.txt")
    t.wait_for("the Windows path in the log", lambda: t.was_given(program, r"M:\note.txt"))
    t.equal(letters(t, program), {"c:", "m:", "n:"}, "drive letters")
    if not t.fake:
        t.check("Music" in command(t, program, r"type M:\note.txt"), "a shared folder cannot be read")
        command(t, program, r"echo no> M:\new.txt")
        command(t, program, r"echo yes> N:\new.txt")
        t.equal(((music / "new.txt").exists(), (work / "new.txt").exists()), (False, True), "new files in both folders")

    # Added while the program runs, a folder needs a restart.
    late = t.mac / "Late"
    late.mkdir()
    (late / "note.txt").write_text("late")
    t.check(not t.program(program["id"])["restart_needed"], "a restart is asked for without a reason")
    t.ocx("folder", program["id"], "add", late)
    t.check(t.program(program["id"])["restart_needed"], "no restart is asked for")
    t.ocx_fails("bottle-busy", "open", program["id"], "--file", late / "note.txt")
    t.ocx("stop", program["id"])
    t.check(not t.program(program["id"])["restart_needed"], "a stopped program needs no restart")

    # An unplugged folder does not keep the program from opening. A removed one loses its letter.
    shutil.rmtree(music)
    t.ocx("folder", program["id"], "remove", "N")
    t.open(program, "--file", late / "note.txt")
    t.equal(letters(t, program), {"c:", "o:"}, "drive letters after unplugging M and removing N")
    t.ocx("stop", program["id"])


def shared(t, program):
    return [(folder["letter"], folder["path"], folder["writable"]) for folder in t.bottle(program)["folder"]]


def letters(t, program):
    """Those the program got, without `y:`, which every program has for the system's fonts."""
    return {path.name for path in (t.tree(program) / "dosdevices").iterdir() if len(path.name) == 2} - {"y:"}


def command(t, program, line):
    return str(t.ocx("run", program["id"], "--", "cmd", "/c", line))
