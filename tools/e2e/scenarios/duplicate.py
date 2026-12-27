"""A copy of a program is independent: its own bottle and files, both can run, removing one leaves the other."""
OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.hello())
    marker = r"C:\users\user\AppData\Local\save.txt"
    save(t, program, marker, "one")
    t.ocx("duplicate", program["id"], limit=t.patience)

    both = t.programs()
    t.equal(len(both), 2, "programs")
    copy = next(p for p in both if p["id"] != program["id"])
    t.check(copy["bottle"] != program["bottle"], "the copy shares the bottle")
    t.check(t.bottle(copy)["files_folder"] != t.bottle(program)["files_folder"], "the copy shares the files folder")
    t.check(copy["launcher_path"] != program["launcher_path"], "the copy shares the launcher")

    t.equal(t.mac_path(copy, marker).read_text(), "one", "the save in the copy")
    save(t, copy, marker, "two")
    t.equal(t.mac_path(program, marker).read_text(), "one", "the save in the original")

    t.open(program)
    t.open(copy)
    t.ocx("stop", copy["id"])
    t.equal(t.program(program["id"])["state"], "running", "the original after stopping the copy")
    t.ocx("remove", copy["id"])
    t.equal(t.program(program["id"])["state"], "running", "the original after removing the copy")
    t.ocx("stop", program["id"])


def save(t, program, windows, text):
    path = t.mac_path(program, windows)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
