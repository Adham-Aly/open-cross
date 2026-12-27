"""Notepad++: installer and zip; opens documents; update, undo, remove and install again."""
import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 3000

INSTALLER = "npp.8.9.9.1.Installer.x64.exe"
ZIP = "npp.8.9.9.1.portable.x64.zip"


def scenario(t):
    t.set_up()

    program = real.install(t, INSTALLER)
    real.check_entry(t, program, "Notepad++", "notepad++.exe", "nsis", True)
    real.check_life(t, program, title="Notepad++")
    documents_open(t, program)

    # The same version once more stands for an update of the program in its bottle.
    before = t.bottle(program)["live_tree"]
    t.ocx("install", real.file(INSTALLER), "--bottle", program["bottle"], "--wait", limit=t.patience)
    t.equal([p["id"] for p in t.programs()], [program["id"]], "programs after an update")
    t.check(t.program(program["id"])["can_undo_install"], "the update cannot be undone")
    t.ocx("undo", program["id"])
    t.equal(t.trees(program), [before], "trees after undo")
    real.open_it(t, program)
    real.stop(t, program)

    t.ocx("remove", program["id"])
    t.equal(t.programs(), [], "programs after remove")
    again = real.install(t, INSTALLER)
    t.check(not (real.documents(t, again) / "second.txt").exists(), "its documents are still there")
    real.open_it(t, again)
    real.stop(t, again)
    t.ocx("remove", again["id"])

    portable = real.install(t, ZIP, flags=("--choose", "notepad++.exe"))
    real.check_entry(t, portable, "Notepad++", "notepad++.exe")
    real.check_life(t, portable, title="Notepad++")
    documents_open(t, portable)
    t.ocx("remove", portable["id"])


def documents_open(t, program):
    letter = t.mac / "Grüße aus Zürich.txt"
    letter.write_text("hello from the Mac")
    t.ocx_fails("no-access", "open", program["id"], "--file", letter)
    real.open_it(t, program, "--file", letter, "--copy")
    shown = real.wait_for_title(t, program, letter.name)
    t.check("hello from the Mac" in shown, f"the text is not in the window:\n{shown}")
    # A second one goes to the window that is open.
    second = real.documents(t, program) / "second.txt"
    second.write_text("number two")
    t.ocx("open", program["id"], "--file", second)
    shown = real.wait_for_title(t, program, "second.txt")
    t.check("number two" in shown, f"the text is not in the window:\n{shown}")
    real.close(t, program, "Notepad++")
    t.wait_for("the session to end", lambda: not real.is_running(t, program))
    t.equal(t.program(program["id"])["problem"], None, "problem after closing the window")
