"""A program that still does not start: its set-up files are offered, those that are picked run in one go, and one Undo takes them all back."""
import shutil

from fixtures import Fixture

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    program = t.install(Fixture(download(t)), "--choose", "Cave.exe")
    before = t.bottle(program)

    # Nobody can tell from the outside what it lacks. The set-up files that came with it are the next thing to try.
    t.ocx("open", program["id"], limit=t.patience)
    t.wait_ended(program)
    problem = t.ocx("problem", program["id"])
    t.equal(problem["code"], "crashed", "the problem")
    t.check("run-setup-files" in problem["actions"], f"the set-up files are not among the ways out: {problem['actions']}")
    offered = t.ocx("setup-files", program["id"])
    names = [file_name(each) for each in offered]
    t.equal(sorted(names), ["a.exe", "b.exe", "broken setup.exe", "codec setup.exe"], "what is offered")
    ticked = [file_name(each) for each in offered if each["is_likely"]]
    t.check("a.exe" in ticked and "b.exe" not in ticked, f"ticked beforehand: {ticked}")
    t.check(all(each["name"] and not each["was_run"] for each in offered), f"what they are is not said: {offered}")

    order = ["codec setup.exe", "broken setup.exe", "a.exe"]
    known = len(t.sessions(program))
    _, said = t.start("setup-files", program["id"], "--run", *order).finish(t.patience)
    t.check("setup-incomplete" in str(said) and "broken setup.exe" in str(said), f"nothing says which one failed: {said}")
    after = t.bottle(program)
    t.equal((after["live_tree"], after["previous_tree"]), (before["live_tree"] + 1, before["live_tree"]), "one restore point for all")
    t.equal([each["name"] for each in t.ocx("additions", program["id"])], ["codec setup.exe", "Visual C++ 2022"], "what worked, in this order")
    t.check(t.mac_path(program, r"C:\windows\system32\mfc140u.dll").exists(), "Microsoft's installer did not run")
    t.wait_for("the program to be started again", lambda: len(t.sessions(program)) > known, t.patience)
    run = {file_name(each) for each in t.ocx("setup-files", program["id"]) if each["was_run"]}
    t.equal(run, {"codec setup.exe", "a.exe"}, "known to have run")
    t.wait_for("it to end", lambda: t.program(program["id"])["state"] == "idle", t.patience)

    t.ocx("undo", program["id"], limit=t.patience)
    t.equal(t.bottle(program).get("additions"), None, "additions after Undo")
    t.check(not t.mac_path(program, r"C:\windows\system32\mfc140u.dll").exists(), "the component is still there after Undo")
    t.nothing_left_of_jobs()


def download(t):
    """A game that crashes on every kind of graphics, with set-up files in a folder of its own."""
    folder = t.mac / "Cave"
    (folder / "Extras").mkdir(parents=True)
    fixture = t.fixtures.crash()
    shutil.move(fixture.path, folder / "Cave.exe")
    for arch, name in (("x64", "a.exe"), ("x86", "b.exe")):
        shutil.move(t.fixtures.visual_c(arch), folder / "Extras" / name)
    for name, options in (("codec setup.exe", {"name": "Fx Codec"}), ("broken setup.exe", {"exit": 7, "nothing": True})):
        setup = t.fixtures.setup("nsis", **options).path
        shutil.copy(setup, folder / "Extras" / name)
        if setup.with_suffix(".args").exists():
            shutil.copy(setup.with_suffix(".args"), (folder / "Extras" / name).with_suffix(".args"))
    return folder


def file_name(row):
    return row["path"].rsplit("/", 1)[-1]
