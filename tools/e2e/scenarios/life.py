"""Whole life of a program: engine, inspect, install, open, stop, second install, undo, remove."""
import _launchers
import tomlfile

OPENS_WINDOWS = True


def scenario(t):
    t.set_up(from_nothing=True)
    t.check(list((t.support / "engines").glob("*/ready")), "the engine is not marked as ready")
    t.equal(t.programs(), [], "programs in a new library")

    setup = t.fixtures.setup("nsis")
    offer = t.ocx("inspect", setup.path)
    t.equal((offer["title"], offer["action"], offer["silent"]), ("Fx Hello", "install", True), "offer")
    t.equal(t.programs(), [], "programs after only looking at a file")

    program = t.install(setup)
    t.equal(program["name"], "Fx Hello", "name")
    t.check(not program["can_undo_install"], "the first install cannot be undone, only removed")
    t.equal([p["id"] for p in t.programs()], [program["id"]], "programs in the library")
    t.check(t.entry(program)["target"]["path"].lower().endswith("fx-hello.exe"), "the target is not the program")
    receipt = t.receipt(program)
    t.equal((receipt["family"], receipt["silent"], receipt["exit_code"]), ("nsis", True, 0), "receipt")
    t.nothing_left_of_jobs()
    t.nothing_runs()

    launcher = t.launchers / "Fx Hello.app"
    _launchers.check(t, launcher)
    content = tomlfile.load(launcher / "Contents/Resources/launcher.toml")
    t.equal((content["bottle"], content["program"]), (program["bottle"], program["id"]), "launcher")

    t.open(program)
    t.equal(t.program(program["id"])["state"], "running", "state of an open program")
    t.ocx("stop", program["id"])
    t.equal(t.engine_processes(), {}, "engine processes after Stop")
    t.equal(t.sessions(program)[-1]["outcome"], "stopped", "outcome")
    t.equal(t.program(program["id"])["state"], "idle", "state after Stop")

    # A second program in the same bottle, and back again.
    first_tree = t.bottle(program)["live_tree"]
    note = t.mac_path(program, r"C:\users\user\Documents") / "note.txt"
    note.write_text("kept")
    second = t.install(t.fixtures.setup("inno", name="Fx Second"), "--bottle", program["bottle"])
    bottle = t.bottle(program)
    t.equal(bottle["previous_tree"], first_tree, "previous tree")
    t.check(bottle["live_tree"] > first_tree, "the second install did not get its own tree")
    t.equal(len(t.programs()), 2, "programs after the second install")
    t.check(t.program(program["id"])["can_undo_install"], "the second install can be undone")

    t.ocx("undo", program["id"])
    t.equal([p["id"] for p in t.programs()], [program["id"]], "programs after undo")
    t.equal(t.bottle(program)["live_tree"], first_tree, "live tree after undo")
    t.equal(t.trees(program), [first_tree], "trees after undo")
    t.check(not (t.launchers / "Fx Second.app").exists(), f"the launcher of {second['name']} is still there")
    t.equal(note.read_text(), "kept", "a document after undo")

    files = t.files / "Files" / bottle["files_folder"]
    t.ocx("remove", program["id"])
    t.equal(t.programs(), [], "programs after remove")
    t.check(not t.bottle_folder(program).exists(), "the bottle is still there")
    t.check(not (t.support / "logs" / program["id"]).exists(), "the logs are still there")
    t.check(not launcher.exists(), "the launcher is still there")
    t.check(not files.exists(), "its files are still there")

    # Installed again, it begins anew.
    again = t.install(setup)
    t.check(not (t.mac_path(again, r"C:\users\user\Documents") / "note.txt").exists(), "a document of the deleted program")
